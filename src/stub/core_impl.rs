use crate::common::IsValidTid;
use crate::common::Signal;
use crate::conn::Connection;
use crate::protocol::Packet;
use crate::protocol::PacketParseError;
use crate::protocol::ResponseWriter;
use crate::protocol::SpecificIdKind;
use crate::protocol::commands::Command;
use crate::stub::error::InternalError;
use crate::target::Target;
use core::marker::PhantomData;

pub(crate) use registers::required_packet_buffer_size;

/// Common imports used by >50% of all extensions.
///
/// Do not clutter this prelude with types only used by a few extensions.
mod prelude {
    pub(super) use crate::common::IsValidTid;
    pub(super) use crate::conn::Connection;
    pub(super) use crate::internal::BeBytes;
    pub(super) use crate::protocol::ResponseWriter;
    pub(super) use crate::stub::core_impl::GdbStubImpl;
    pub(super) use crate::stub::core_impl::HandlerStatus;
    pub(super) use crate::stub::core_impl::target_result_ext::TargetResultExt;
    pub(super) use crate::stub::error::InternalError as Error;
    pub(super) use crate::target::Target;
}

mod auxv;
mod base;
mod breakpoints;
mod catch_syscalls;
mod error_messages;
mod exec_file;
mod extended_mode;
mod flash;
mod host_io;
mod host_process_info;
mod libraries;
mod lldb_register_info;
mod memory_map;
mod monitor_cmd;
mod no_ack_mode;
mod registers;
mod resume;
mod reverse_exec;
mod section_offsets;
mod single_register_access;
mod target_xml;
mod thread_extra_info;
mod tracepoints;
mod wasm;
mod x_lowcase_packet;
mod x_upcase_packet;

pub(crate) mod target_result_ext {
    use crate::stub::error::InternalError;
    use crate::target::TargetError;

    /// Extension trait to ease working with `TargetResult` in the GdbStub
    /// implementation.
    pub(super) trait TargetResultExt<V, T, C> {
        /// Encapsulates the boilerplate associated with handling
        /// `TargetError`s, such as bailing-out on Fatal errors, or
        /// returning response codes.
        fn handle_error(self) -> Result<V, InternalError<T, C>>;
    }

    impl<V, T, C> TargetResultExt<V, T, C> for Result<V, TargetError<T>> {
        fn handle_error(self) -> Result<V, InternalError<T, C>> {
            let err = match self {
                Ok(v) => return Ok(v),
                Err(TargetError::Fatal(e)) => return Err(InternalError::TargetError(e)),
                // Recoverable errors:
                // Error code 121 corresponds to `EREMOTEIO` lol
                Err(TargetError::NonFatal) => InternalError::NonFatalError(121),
                Err(TargetError::Errno(code)) => InternalError::NonFatalError(code),
                #[cfg(feature = "alloc")]
                Err(TargetError::ErrnoWithMsg(code, msg)) => {
                    InternalError::NonFatalErrorWithMsg(code, msg)
                }
                #[cfg(feature = "std")]
                Err(TargetError::Io(e)) => InternalError::NonFatalErrorWithMsg(
                    e.raw_os_error().unwrap_or(121) as u8,
                    e.to_string().into(),
                ),
            };

            Err(err)
        }
    }
}

/// Describes why the GDB session ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisconnectReason {
    /// Target exited with given status code
    TargetExited(u8),
    /// Target terminated with given signal
    TargetTerminated(Signal),
    /// GDB issued a disconnect command
    Disconnect,
    /// GDB issued a kill command
    Kill,
}

pub enum State {
    Pump,
    DoResume,
    CtrlCInterrupt,
    Disconnect(DisconnectReason),
}

pub(crate) struct GdbStubImpl<T: Target, C: Connection> {
    _target: PhantomData<T>,
    _connection: PhantomData<C>,

    current_mem_tid: T::Tid,
    // FUTURE: this should get switched over to T::Tid as well
    current_resume_tid: Option<SpecificIdKind>,
    features: ProtocolFeatures,
}

pub enum HandlerStatus {
    Handled,
    NeedsOk,
    NoResponse(State),
    DoResume,
    Disconnect(DisconnectReason),
}

impl<T: Target, C: Connection> GdbStubImpl<T, C> {
    pub fn new() -> GdbStubImpl<T, C> {
        GdbStubImpl {
            _target: PhantomData,
            _connection: PhantomData,

            // NOTE: unless the GDB client resumes the target without ever
            // having selected a thread, `current_mem_tid` is never queried
            // prior to being set (via the 'H' packet), so it's fine to use a
            // dummy value here.
            //
            // The alternative would be to use `Option`, and while this would be
            // more "correct", it would introduce a _lot_ of noisy and heavy
            // error handling logic all over the place.
            //
            // Plus, even if the GDB client is acting strangely and doesn't
            // overwrite these values, the target will simply return a non-fatal
            // error, which is totally fine.
            current_mem_tid: T::Tid::sentinel(),
            current_resume_tid: None,
            features: ProtocolFeatures::empty(),
        }
    }

    /// The thread(s) that `c`, `s`, and `bs` act on.
    fn resume_tid(&self) -> SpecificIdKind {
        // default to whatever thread was last selected / last stopped
        self.current_resume_tid.unwrap_or(SpecificIdKind::WithId(
            self.current_mem_tid.into_fully_qualified_tid(),
        ))
    }

    pub fn handle_packet(
        &mut self,
        target: &mut T,
        conn: &mut C,
        packet: Packet<'_>,
    ) -> Result<State, InternalError<T::Error, C::Error>> {
        match packet {
            Packet::Ack => Ok(State::Pump),
            Packet::Nack if self.features.no_ack_mode() => Ok(State::Pump),
            Packet::Nack => Err(InternalError::ClientSentNack),
            Packet::Interrupt => {
                debug!("<-- interrupt packet");
                Ok(State::CtrlCInterrupt)
            }
            Packet::Command(buf) => {
                // Acknowledge the command
                if !self.features.no_ack_mode() {
                    conn.write(b'+').map_err(InternalError::conn_write)?;
                    // Make sure to immediately ack that a packet has been
                    // received, as the target may not immediately respond to
                    // all incoming packets (e.g: the target will silently
                    // resume after receiving a `vCont`, and only send a stop
                    // reason at some indeterminate future point in time).
                    //
                    // If we don't ack the packet immediately upon receipt -
                    // clients are forced to assume that the packet got dropped,
                    // and will attempt retransmission.
                    conn.flush().map_err(InternalError::conn_write)?;
                }

                let mut res = ResponseWriter::new(conn, target.use_rle());
                // NOTE: keep this right next to `handle_command`. With nothing
                // in between, LLVM is able to jump straight from matching a
                // packet to handling it, without ever constructing a `Command`.
                //
                // See docs/command_dispatch_exploration.md
                let command = Command::from_packet(target, buf).ok_or(
                    InternalError::PacketParse(PacketParseError::MalformedCommand),
                )?;
                let disconnect_reason = match self.handle_command(&mut res, target, command) {
                    Ok(HandlerStatus::Handled) => None,
                    Ok(HandlerStatus::NeedsOk) => {
                        res.write_str("OK");
                        None
                    }
                    Ok(HandlerStatus::NoResponse(state)) => return Ok(state),
                    Ok(HandlerStatus::DoResume) => return Ok(State::DoResume),
                    Ok(HandlerStatus::Disconnect(reason)) => Some(reason),
                    // HACK: handling this "dummy" error is required as part of
                    // the `TargetResultExt::handle_error()` machinery.
                    Err(InternalError::NonFatalError(code)) => {
                        res.write_str("E");
                        res.write_num(code);
                        None
                    }
                    #[cfg(feature = "alloc")]
                    Err(InternalError::NonFatalErrorWithMsg(code, msg)) => {
                        self.features.write_error_start(&mut res, code);
                        self.features.write_error_msg(&mut res, msg.as_bytes());
                        None
                    }
                    Err(e) => return Err(e),
                };

                res.flush()?;

                let state = match disconnect_reason {
                    Some(reason) => State::Disconnect(reason),
                    None => State::Pump,
                };

                Ok(state)
            }
        }
    }

    fn handle_command(
        &mut self,
        res: &mut ResponseWriter<'_, C>,
        target: &mut T,
        cmd: Command<'_>,
    ) -> Result<HandlerStatus, InternalError<T::Error, C::Error>> {
        match cmd {
            // `handle_X` methods are defined in the `ext` module
            Command::Base(cmd) => self.handle_base(res, target, cmd),
            Command::TargetXml(cmd) => self.handle_target_xml(res, target, cmd),
            Command::Resume(cmd) => self.handle_stop_resume(res, target, cmd),
            Command::ErrorMessages(cmd) => self.handle_error_messages(res, target, cmd),
            Command::NoAckMode(cmd) => self.handle_no_ack_mode(res, target, cmd),
            Command::XLowcasePacket(cmd) => self.handle_x_lowcase_packet(res, target, cmd),
            Command::XUpcasePacket(cmd) => self.handle_x_upcase_packet(res, target, cmd),
            Command::SingleRegisterAccess(cmd) => {
                self.handle_single_register_access(res, target, cmd)
            }
            Command::Breakpoints(cmd) => self.handle_breakpoints(res, target, cmd),
            Command::CatchSyscalls(cmd) => self.handle_catch_syscalls(res, target, cmd),
            Command::ExtendedMode(cmd) => self.handle_extended_mode(res, target, cmd),
            Command::MonitorCmd(cmd) => self.handle_monitor_cmd(res, target, cmd),
            Command::SectionOffsets(cmd) => self.handle_section_offsets(res, target, cmd),
            Command::ReverseCont(cmd) => self.handle_reverse_cont(res, target, cmd),
            Command::ReverseStep(cmd) => self.handle_reverse_step(res, target, cmd),
            Command::MemoryMap(cmd) => self.handle_memory_map(res, target, cmd),
            Command::FlashOperations(cmd) => self.handle_flash_operations(res, target, cmd),
            Command::HostIo(cmd) => self.handle_host_io(res, target, cmd),
            Command::ExecFile(cmd) => self.handle_exec_file(res, target, cmd),
            Command::Auxv(cmd) => self.handle_auxv(res, target, cmd),
            Command::ThreadExtraInfo(cmd) => self.handle_thread_extra_info(res, target, cmd),
            Command::LldbRegisterInfo(cmd) => self.handle_lldb_register_info(res, target, cmd),
            Command::LibrariesSvr4(cmd) => self.handle_libraries_svr4(res, target, cmd),
            Command::Libraries(cmd) => self.handle_libraries(res, target, cmd),
            Command::Tracepoints(cmd) => self.handle_tracepoints(res, target, cmd),
            Command::HostInfo(cmd) => self.handle_host_info(res, target, cmd),
            Command::ProcessInfo(cmd) => self.handle_process_info(res, target, cmd),
            Command::Wasm(cmd) => self.handle_wasm(res, target, cmd),
            // in the worst case, the command could not be parsed...
            Command::Unknown(cmd) => {
                // HACK: if the user accidentally sends a resume command to a
                // target without resume support, inform them of their mistake +
                // return a dummy stop reason.
                if target.base_ops().resume_ops().is_none() && target.use_resume_stub() {
                    let is_resume_pkt = cmd
                        .first()
                        .map(|c| matches!(c, b'c' | b'C' | b's' | b'S'))
                        .unwrap_or(false);

                    if is_resume_pkt {
                        warn!("attempted to resume target without resume support!");

                        // TODO: omit this message if non-stop mode is active
                        {
                            let mut res = ResponseWriter::new(res.as_conn(), target.use_rle());
                            res.write_str("O");
                            res.write_hex_buf(b"target has not implemented `support_resume()`\n");
                            res.flush()?;
                        }

                        res.write_str("S05");
                    }
                }

                // doesn't end up in the binary if logging is compiled out
                #[allow(clippy::disallowed_methods)]
                {
                    info!("Unknown command: {:?}", core::str::from_utf8(cmd));
                }
                Ok(HandlerStatus::Handled)
            }
        }
    }
}

#[derive(Copy, Clone)]
#[repr(transparent)]
struct ProtocolFeatures(u8);

// This bitflag is not part of the protocol - it is an internal implementation
// detail. The alternative would be to use multiple `bool` fields, which wastes
// space in minimal `gdbstub` configurations.
bitflags::bitflags! {
    impl ProtocolFeatures: u8 {
        const NO_ACK_MODE = 1 << 0;
        const MULTIPROCESS = 1 << 1;
        const GDB_ERROR_MESSAGE = 1 << 2;
        const LLDB_ERROR_STRINGS = 1 << 3;
    }
}

impl ProtocolFeatures {
    #[inline(always)]
    fn no_ack_mode(&self) -> bool {
        self.contains(ProtocolFeatures::NO_ACK_MODE)
    }

    #[inline(always)]
    fn set_no_ack_mode(&mut self, val: bool) {
        self.set(ProtocolFeatures::NO_ACK_MODE, val)
    }

    #[inline(always)]
    fn multiprocess(&self) -> bool {
        self.contains(ProtocolFeatures::MULTIPROCESS)
    }

    #[inline(always)]
    fn set_multiprocess(&mut self, val: bool) {
        self.set(ProtocolFeatures::MULTIPROCESS, val)
    }

    #[inline(always)]
    #[cfg_attr(not(feature = "alloc"), allow(dead_code))]
    fn gdb_error_message(&self) -> bool {
        self.contains(ProtocolFeatures::GDB_ERROR_MESSAGE)
    }

    #[inline(always)]
    fn set_gdb_error_message(&mut self, val: bool) {
        self.set(ProtocolFeatures::GDB_ERROR_MESSAGE, val)
    }

    #[inline(always)]
    #[cfg_attr(not(feature = "alloc"), allow(dead_code))]
    fn lldb_error_strings(&self) -> bool {
        self.contains(ProtocolFeatures::LLDB_ERROR_STRINGS)
    }

    #[inline(always)]
    fn set_lldb_error_strings(&mut self, val: bool) {
        self.set(ProtocolFeatures::LLDB_ERROR_STRINGS, val)
    }
}
