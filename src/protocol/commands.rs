// modules and types are named after the packets
#![allow(non_snake_case, non_camel_case_types)]

use crate::protocol::packet::PacketBuf;
use crate::protocol::packet::WholePacketBuf;
use crate::target::Target;
use crate::target::TargetDescriptionXml;
use crate::target::has_error_messages;
use crate::target::has_lldb_register_info;

/// Common imports used by >50% of all packet parsers.
///
/// Do not clutter this prelude with types only used by a few packets.
pub mod prelude {
    pub use crate::protocol::commands::ParseCommand;
    pub use crate::protocol::commands::ParseWholeBufCommand;
    pub use crate::protocol::common::hex::decode_hex;
    pub use crate::protocol::common::hex::decode_hex_buf;
    pub use crate::protocol::common::split::SplitExt;
    pub use crate::protocol::packet::PacketBuf;
    pub use crate::protocol::packet::WholePacketBuf;
    pub use core::convert::TryFrom;
    pub use core::convert::TryInto;
}

pub trait ParseCommand<'a>: Sized {
    /// Try to parse a packet from the packet buffer.
    fn from_packet(buf: PacketBuf<'a>) -> Option<Self>;
}

/// Like [`ParseCommand`], for packets that reuse the entire packet buffer
/// (including the space occupied by the incoming packet itself).
pub trait ParseWholeBufCommand<'a>: Sized {
    /// Try to parse a packet from the packet buffer.
    fn from_packet(buf: WholePacketBuf<'a>) -> Option<Self>;
}

// To add a packet:
//
// 1. Declare its module below
// 2. Add it to the corresponding extension enum in `ext`
// 3. Match its prefix in `Command::from_packet`
//
// The compiler (or clippy) will flag any missing step.

pub mod _QCatchSyscalls;
pub mod _QDisableRandomization;
pub mod _QEnableErrorStrings;
pub mod _QEnvironmentHexEncoded;
pub mod _QEnvironmentReset;
pub mod _QEnvironmentUnset;
pub mod _QSetWorkingDir;
pub mod _QStartNoAckMode;
pub mod _QStartupWithShell;
pub mod _QTBuffer_upcase;
pub mod _QTDP;
pub mod _QTDPsrc;
pub mod _QTFrame;
pub mod _QTStart;
pub mod _QTStop;
pub mod _QTinit;
pub mod _bc;
pub mod _bs;
pub mod _c;
pub mod _d_upcase;
pub mod _g;
pub mod _g_upcase;
pub mod _h_upcase;
pub mod _k;
pub mod _m;
pub mod _m_upcase;
pub mod _p;
pub mod _p_upcase;
pub mod _qAttached;
pub mod _qC;
pub mod _qCRC;
pub mod _qHostInfo;
pub mod _qOffsets;
pub mod _qProcessInfo;
pub mod _qRcmd;
pub mod _qRegisterInfo;
pub mod _qSupported;
pub mod _qTBuffer;
pub mod _qTP;
pub mod _qTStatus;
pub mod _qTfP;
pub mod _qTfV;
pub mod _qThreadExtraInfo;
pub mod _qTsP;
pub mod _qTsV;
pub mod _qWasmCallStack;
pub mod _qWasmGlobal;
pub mod _qWasmLocal;
pub mod _qWasmStackValue;
pub mod _qXfer_auxv_read;
pub mod _qXfer_exec_file;
pub mod _qXfer_features_read;
pub mod _qXfer_libraries_read;
pub mod _qXfer_libraries_svr4_read;
pub mod _qXfer_memory_map;
pub mod _qfThreadInfo;
pub mod _qsThreadInfo;
pub mod _r_upcase;
pub mod _s;
pub mod _t_upcase;
pub mod _vAttach;
pub mod _vCont;
pub mod _vFile_close;
pub mod _vFile_fstat;
pub mod _vFile_open;
pub mod _vFile_pread;
pub mod _vFile_pwrite;
pub mod _vFile_readlink;
pub mod _vFile_setfs;
pub mod _vFile_unlink;
pub mod _vFlashDone;
pub mod _vFlashErase;
pub mod _vFlashWrite;
pub mod _vKill;
pub mod _vRun;
pub mod _x_lowcase;
pub mod _x_upcase;
pub mod breakpoint;
pub mod exclamation_mark;
pub mod question_mark;

/// Packet enums grouped by protocol extension.
#[allow(clippy::enum_variant_names, clippy::upper_case_acronyms)]
pub mod ext {
    pub enum Base<'a> {
        QuestionMark(super::question_mark::QuestionMark),
        D(super::_d_upcase::D),
        g(super::_g::g<'a>),
        G(super::_g_upcase::G<'a>),
        H(super::_h_upcase::H),
        k(super::_k::k),
        m(super::_m::m<'a>),
        M(super::_m_upcase::M<'a>),
        qAttached(super::_qAttached::qAttached),
        qfThreadInfo(super::_qfThreadInfo::qfThreadInfo),
        qsThreadInfo(super::_qsThreadInfo::qsThreadInfo),
        qSupported(super::_qSupported::qSupported<'a>),
        T(super::_t_upcase::T),
        vKill(super::_vKill::vKill),
    }

    pub enum TargetXml<'a> {
        qXferFeaturesRead(super::_qXfer_features_read::qXferFeaturesRead<'a>),
    }

    pub enum Resume<'a> {
        c(super::_c::c<'a>),
        s(super::_s::s<'a>),
        vCont(super::_vCont::vCont<'a>),
    }

    pub enum XLowcasePacket<'a> {
        x(super::_x_lowcase::x<'a>),
    }

    pub enum XUpcasePacket<'a> {
        X(super::_x_upcase::X<'a>),
    }

    pub enum ErrorMessages {
        QEnableErrorStrings(super::_QEnableErrorStrings::QEnableErrorStrings),
    }

    pub enum NoAckMode {
        QStartNoAckMode(super::_QStartNoAckMode::QStartNoAckMode),
    }

    pub enum SingleRegisterAccess<'a> {
        p(super::_p::p<'a>),
        P(super::_p_upcase::P<'a>),
    }

    pub enum ExtendedMode<'a> {
        ExclamationMark(super::exclamation_mark::ExclamationMark),
        qCRC(super::_qCRC::qCRC),
        qC(super::_qC::qC),
        QDisableRandomization(super::_QDisableRandomization::QDisableRandomization),
        QEnvironmentHexEncoded(super::_QEnvironmentHexEncoded::QEnvironmentHexEncoded<'a>),
        QEnvironmentReset(super::_QEnvironmentReset::QEnvironmentReset),
        QEnvironmentUnset(super::_QEnvironmentUnset::QEnvironmentUnset<'a>),
        QSetWorkingDir(super::_QSetWorkingDir::QSetWorkingDir<'a>),
        QStartupWithShell(super::_QStartupWithShell::QStartupWithShell),
        R(super::_r_upcase::R),
        vAttach(super::_vAttach::vAttach),
        vRun(super::_vRun::vRun<'a>),
    }

    pub enum MonitorCmd<'a> {
        qRcmd(super::_qRcmd::qRcmd<'a>),
    }

    pub enum SectionOffsets {
        qOffsets(super::_qOffsets::qOffsets),
    }

    pub enum ReverseCont {
        bc(super::_bc::bc),
    }

    pub enum ReverseStep {
        bs(super::_bs::bs),
    }

    pub enum MemoryMap<'a> {
        qXferMemoryMapRead(super::_qXfer_memory_map::qXferMemoryMapRead<'a>),
    }

    pub enum FlashOperations<'a> {
        vFlashErase(super::_vFlashErase::vFlashErase<'a>),
        vFlashWrite(super::_vFlashWrite::vFlashWrite<'a>),
        vFlashDone(super::_vFlashDone::vFlashDone),
    }

    pub enum Auxv<'a> {
        qXferAuxvRead(super::_qXfer_auxv_read::qXferAuxvRead<'a>),
    }

    pub enum ExecFile<'a> {
        qXferExecFileRead(super::_qXfer_exec_file::qXferExecFileRead<'a>),
    }

    pub enum HostIo<'a> {
        vFileOpen(super::_vFile_open::vFileOpen<'a>),
        vFileClose(super::_vFile_close::vFileClose),
        vFilePread(super::_vFile_pread::vFilePread<'a>),
        vFilePwrite(super::_vFile_pwrite::vFilePwrite<'a>),
        vFileFstat(super::_vFile_fstat::vFileFstat),
        vFileUnlink(super::_vFile_unlink::vFileUnlink<'a>),
        vFileReadlink(super::_vFile_readlink::vFileReadlink<'a>),
        vFileSetfs(super::_vFile_setfs::vFileSetfs),
    }

    pub enum CatchSyscalls<'a> {
        QCatchSyscalls(super::_QCatchSyscalls::QCatchSyscalls<'a>),
    }

    pub enum ThreadExtraInfo {
        qThreadExtraInfo(super::_qThreadExtraInfo::qThreadExtraInfo),
    }

    pub enum LldbRegisterInfo {
        qRegisterInfo(super::_qRegisterInfo::qRegisterInfo),
    }

    pub enum LibrariesSvr4<'a> {
        qXferLibrariesSvr4Read(super::_qXfer_libraries_svr4_read::qXferLibrariesSvr4Read<'a>),
    }

    pub enum Libraries<'a> {
        qXferLibrariesRead(super::_qXfer_libraries_read::qXferLibrariesRead<'a>),
    }

    pub enum Tracepoints<'a> {
        QTDPsrc(super::_QTDPsrc::QTDPsrc<'a>),
        QTDP(super::_QTDP::QTDP<'a>),
        QTinit(super::_QTinit::QTinit),
        QTBuffer(super::_QTBuffer_upcase::QTBuffer),
        QTStart(super::_QTStart::QTStart),
        QTStop(super::_QTStop::QTStop),
        QTFrame(super::_QTFrame::QTFrame<'a>),
        qTBuffer(super::_qTBuffer::qTBuffer),
        qTStatus(super::_qTStatus::qTStatus),
        qTP(super::_qTP::qTP<'a>),
        qTfP(super::_qTfP::qTfP),
        qTsP(super::_qTsP::qTsP),
        qTfV(super::_qTfV::qTfV),
        qTsV(super::_qTsV::qTsV),
    }

    pub enum HostInfo {
        qHostInfo(super::_qHostInfo::qHostInfo),
    }

    pub enum ProcessInfo {
        qProcessInfo(super::_qProcessInfo::qProcessInfo),
    }

    pub enum Wasm<'a> {
        qWasmCallStack(super::_qWasmCallStack::qWasmCallStack),
        qWasmLocal(super::_qWasmLocal::qWasmLocal<'a>),
        qWasmGlobal(super::_qWasmGlobal::qWasmGlobal<'a>),
        qWasmStackValue(super::_qWasmStackValue::qWasmStackValue<'a>),
    }

    pub enum Breakpoints<'a> {
        z(super::breakpoint::BasicBreakpoint<'a>),
        Z(super::breakpoint::BasicBreakpoint<'a>),
        // Bytecode hasn't yet been plumbed all the way through
        #[allow(dead_code)]
        ZWithBytecode(super::breakpoint::BytecodeBreakpoint<'a>),
    }
}

/// GDB commands
pub enum Command<'a> {
    Base(ext::Base<'a>),
    TargetXml(ext::TargetXml<'a>),
    Resume(ext::Resume<'a>),
    XLowcasePacket(ext::XLowcasePacket<'a>),
    XUpcasePacket(ext::XUpcasePacket<'a>),
    NoAckMode(ext::NoAckMode),
    ErrorMessages(ext::ErrorMessages),
    SingleRegisterAccess(ext::SingleRegisterAccess<'a>),
    ExtendedMode(ext::ExtendedMode<'a>),
    MonitorCmd(ext::MonitorCmd<'a>),
    SectionOffsets(ext::SectionOffsets),
    ReverseCont(ext::ReverseCont),
    ReverseStep(ext::ReverseStep),
    MemoryMap(ext::MemoryMap<'a>),
    FlashOperations(ext::FlashOperations<'a>),
    Auxv(ext::Auxv<'a>),
    ExecFile(ext::ExecFile<'a>),
    HostIo(ext::HostIo<'a>),
    CatchSyscalls(ext::CatchSyscalls<'a>),
    ThreadExtraInfo(ext::ThreadExtraInfo),
    LldbRegisterInfo(ext::LldbRegisterInfo),
    LibrariesSvr4(ext::LibrariesSvr4<'a>),
    Libraries(ext::Libraries<'a>),
    Tracepoints(ext::Tracepoints<'a>),
    HostInfo(ext::HostInfo),
    ProcessInfo(ext::ProcessInfo),
    Wasm(ext::Wasm<'a>),
    Breakpoints(ext::Breakpoints<'a>),
    Unknown(&'a [u8]),
}

/// If `$buf` starts with `$name`, parse it and return early.
macro_rules! packet {
    ($buf:ident, $name:literal => $ext:ident::$command:ident) => {
        #[allow(clippy::string_lit_as_bytes)]
        if $buf.strip_prefix($name.as_bytes()) {
            crate::__dead_code_marker!($name, "prefix_match");
            let cmd = ParseCommand::from_packet($buf)?;
            return Some(Command::$ext(ext::$ext::$command(cmd)));
        }
    };
}

/// Like [`packet!`], for packets that reuse the entire packet buffer.
macro_rules! whole_buf_packet {
    ($buf:ident, $body:ident, $name:literal => $ext:ident::$command:ident) => {
        #[allow(clippy::string_lit_as_bytes)]
        if $body.starts_with($name.as_bytes()) {
            crate::__dead_code_marker!($name, "prefix_match");
            let cmd = ParseWholeBufCommand::from_packet($buf.strip($name.len()))?;
            return Some(Command::$ext(ext::$ext::$command(cmd)));
        }
    };
}

impl<'a> Command<'a> {
    // DEVNOTE: LLVM's inlining decision here has an outsized effect on binary
    // size:
    //
    // - Small stubs rely on `from_packet` being inlined; forcing
    //   `#[inline(never)]` inflates them by 0.6-1.5 KB.
    // - Stubs enabling most/all extensions rely on `from_packet` staying
    //   out-of-line; if it shrinks just below LLVM's inlining threshold while
    //   `handle_command` stays out-of-line, the binary can jump by up to ~4 KB.
    //
    // If an optimization unexpectedly regresses binary size, check whether
    // `from_packet` got inlined (e.g: via `cargo bloat`).
    //
    // See "The inlining cliff" in `docs/packet_parsing_exploration.md`.
    pub fn from_packet(target: &mut impl Target, buf: WholePacketBuf<'a>) -> Option<Command<'a>> {
        // See docs/trie_exploration.md for some discussion about why a linear
        // string of `if` statements is actually a totally reasonable way to
        // implement packet dispatch.

        // Packets are matched by prefix, and the first match wins. Always
        // include the trailing delimiter (`:`, `;`, `,`) when a packet has one
        // between its name and arguments: it eliminates a redundant check in
        // `from_packet` and prevents prefix collisions with longer packet names
        // (e.g: LLDB's `vAttachName;` won't be misparsed as a malformed
        // `vAttach;`).

        // Match packets that reuse the entire buffer first. Every other packet
        // only needs the body (plus trailing scratch space), and splitting the
        // buffer eliminates all further bounds checks.
        //
        // This order is required: once the buffer is split, there is no safe
        // way to rejoin it.
        //
        // Because these packets are matched first, ensure their prefixes never
        // collide with (or prefix) any packet matched below.
        let body = buf.body()?;
        whole_buf_packet!(buf, body, "g" => Base::g);
        whole_buf_packet!(buf, body, "m" => Base::m);

        if target.use_x_lowcase_packet() {
            whole_buf_packet!(buf, body, "x" => XLowcasePacket::x);
        }
        if target.base_ops().single_register_access().is_some() {
            whole_buf_packet!(buf, body, "p" => SingleRegisterAccess::p);
        }
        if target.support_host_io().is_some() {
            whole_buf_packet!(buf, body, "vFile:pread:" => HostIo::vFilePread);
        }
        if target.support_wasm().is_some() {
            whole_buf_packet!(buf, body, "qWasmLocal:" => Wasm::qWasmLocal);
            whole_buf_packet!(buf, body, "qWasmGlobal:" => Wasm::qWasmGlobal);
            whole_buf_packet!(buf, body, "qWasmStackValue:" => Wasm::qWasmStackValue);
        }

        let mut buf = buf.split()?;

        packet!(buf, "?" => Base::QuestionMark);
        packet!(buf, "D" => Base::D);
        packet!(buf, "G" => Base::G);
        packet!(buf, "H" => Base::H);
        packet!(buf, "k" => Base::k);
        packet!(buf, "M" => Base::M);
        packet!(buf, "qAttached" => Base::qAttached);
        packet!(buf, "qfThreadInfo" => Base::qfThreadInfo);
        packet!(buf, "qsThreadInfo" => Base::qsThreadInfo);
        packet!(buf, "qSupported:" => Base::qSupported);
        packet!(buf, "T" => Base::T);
        packet!(buf, "vKill;" => Base::vKill);

        if target.use_target_description_xml() != TargetDescriptionXml::Disabled {
            packet!(buf, "qXfer:features:read:" => TargetXml::qXferFeaturesRead);
        }
        if target.base_ops().resume_ops().is_some() {
            packet!(buf, "c" => Resume::c);
            packet!(buf, "s" => Resume::s);
            packet!(buf, "vCont" => Resume::vCont);
        }
        if target.use_x_upcase_packet() {
            packet!(buf, "X" => XUpcasePacket::X);
        }
        if target.use_no_ack_mode() {
            packet!(buf, "QStartNoAckMode" => NoAckMode::QStartNoAckMode);
        }
        if has_error_messages(target) {
            packet!(buf, "QEnableErrorStrings" => ErrorMessages::QEnableErrorStrings);
        }
        if target.base_ops().single_register_access().is_some() {
            packet!(buf, "P" => SingleRegisterAccess::P);
        }
        if target.support_extended_mode().is_some() {
            packet!(buf, "!" => ExtendedMode::ExclamationMark);
            // NOTE: `qCRC` is neither implemented nor part of extended mode. It
            // must be matched before `qC` because dispatch is prefix-based and
            // would otherwise misparse `qCRC` as a malformed `qC`. See
            // `_qCRC.rs`.
            packet!(buf, "qCRC" => ExtendedMode::qCRC);
            packet!(buf, "qC" => ExtendedMode::qC);
            packet!(buf, "QDisableRandomization:" => ExtendedMode::QDisableRandomization);
            packet!(buf, "QEnvironmentHexEncoded:" => ExtendedMode::QEnvironmentHexEncoded);
            packet!(buf, "QEnvironmentReset" => ExtendedMode::QEnvironmentReset);
            packet!(buf, "QEnvironmentUnset:" => ExtendedMode::QEnvironmentUnset);
            packet!(buf, "QSetWorkingDir:" => ExtendedMode::QSetWorkingDir);
            packet!(buf, "QStartupWithShell:" => ExtendedMode::QStartupWithShell);
            packet!(buf, "R" => ExtendedMode::R);
            packet!(buf, "vAttach;" => ExtendedMode::vAttach);
            packet!(buf, "vRun;" => ExtendedMode::vRun);
        }
        if target.support_monitor_cmd().is_some() {
            packet!(buf, "qRcmd," => MonitorCmd::qRcmd);
        }
        if target.support_section_offsets().is_some() {
            packet!(buf, "qOffsets" => SectionOffsets::qOffsets);
        }
        if target.base_ops().reverse_cont().is_some() {
            packet!(buf, "bc" => ReverseCont::bc);
        }
        if target.base_ops().reverse_step().is_some() {
            packet!(buf, "bs" => ReverseStep::bs);
        }
        if target.support_memory_map().is_some() {
            packet!(buf, "qXfer:memory-map:read:" => MemoryMap::qXferMemoryMapRead);
        }
        if target.support_flash_operations().is_some() {
            packet!(buf, "vFlashErase:" => FlashOperations::vFlashErase);
            packet!(buf, "vFlashWrite:" => FlashOperations::vFlashWrite);
            packet!(buf, "vFlashDone" => FlashOperations::vFlashDone);
        }
        if target.support_auxv().is_some() {
            packet!(buf, "qXfer:auxv:read:" => Auxv::qXferAuxvRead);
        }
        if target.support_exec_file().is_some() {
            packet!(buf, "qXfer:exec-file:read:" => ExecFile::qXferExecFileRead);
        }
        if target.support_host_io().is_some() {
            packet!(buf, "vFile:open:" => HostIo::vFileOpen);
            packet!(buf, "vFile:close:" => HostIo::vFileClose);
            packet!(buf, "vFile:pwrite:" => HostIo::vFilePwrite);
            packet!(buf, "vFile:fstat:" => HostIo::vFileFstat);
            packet!(buf, "vFile:unlink:" => HostIo::vFileUnlink);
            packet!(buf, "vFile:readlink:" => HostIo::vFileReadlink);
            packet!(buf, "vFile:setfs:" => HostIo::vFileSetfs);
        }
        if target.support_catch_syscalls().is_some() {
            packet!(buf, "QCatchSyscalls:" => CatchSyscalls::QCatchSyscalls);
        }
        if target.base_ops().thread_extra_info().is_some() {
            packet!(buf, "qThreadExtraInfo," => ThreadExtraInfo::qThreadExtraInfo);
        }
        if has_lldb_register_info(target) {
            packet!(buf, "qRegisterInfo" => LldbRegisterInfo::qRegisterInfo);
        }
        if target.support_libraries_svr4().is_some() {
            packet!(buf, "qXfer:libraries-svr4:read:" => LibrariesSvr4::qXferLibrariesSvr4Read);
        }
        if target.support_libraries().is_some() {
            packet!(buf, "qXfer:libraries:read:" => Libraries::qXferLibrariesRead);
        }
        if target.support_tracepoints().is_some() {
            packet!(buf, "QTDPsrc:" => Tracepoints::QTDPsrc);
            packet!(buf, "QTDP:" => Tracepoints::QTDP);
            packet!(buf, "QTinit" => Tracepoints::QTinit);
            packet!(buf, "QTBuffer:" => Tracepoints::QTBuffer);
            packet!(buf, "QTStart" => Tracepoints::QTStart);
            packet!(buf, "QTStop" => Tracepoints::QTStop);
            packet!(buf, "QTFrame:" => Tracepoints::QTFrame);
            packet!(buf, "qTBuffer:" => Tracepoints::qTBuffer);
            packet!(buf, "qTStatus" => Tracepoints::qTStatus);
            packet!(buf, "qTP:" => Tracepoints::qTP);
            packet!(buf, "qTfP" => Tracepoints::qTfP);
            packet!(buf, "qTsP" => Tracepoints::qTsP);
            // QTDV is unimplemented.
            packet!(buf, "qTfV" => Tracepoints::qTfV);
            packet!(buf, "qTsV" => Tracepoints::qTsV);
        }
        if target.support_host_info().is_some() {
            packet!(buf, "qHostInfo" => HostInfo::qHostInfo);
        }
        if target.support_process_info().is_some() {
            packet!(buf, "qProcessInfo" => ProcessInfo::qProcessInfo);
        }
        if target.support_wasm().is_some() {
            packet!(buf, "qWasmCallStack:" => Wasm::qWasmCallStack);
        }

        // Most packets follow a consistent model of "only enabled when a
        // particular IDET is implemented", but there are some exceptions to
        // this rule that need to be special-cased:
        //
        // # Breakpoint packets (z, Z)
        //
        // Breakpoint packets are special-cased, as the "Z" packet is parsed
        // differently depending on whether or not the target implements the
        // `Agent` extension.
        //
        // While it's entirely possible to eagerly parse the "Z" packet for
        // bytecode, doing so would unnecessary bloat implementations that do
        // not support evaluating agent expressions.
        if let Some(_breakpoint_ops) = target.support_breakpoints() {
            use breakpoint::BasicBreakpoint;
            use breakpoint::BytecodeBreakpoint;

            if buf.strip_prefix(b"z") {
                let cmd = BasicBreakpoint::from_slice(buf.into_body())?;
                return Some(Command::Breakpoints(ext::Breakpoints::z(cmd)));
            }

            if buf.strip_prefix(b"Z") {
                // TODO: agent bytecode currently unimplemented
                if true {
                    let cmd = BasicBreakpoint::from_slice(buf.into_body())?;
                    return Some(Command::Breakpoints(ext::Breakpoints::Z(cmd)));
                } else {
                    let cmd = BytecodeBreakpoint::from_slice(buf.into_body())?;
                    return Some(Command::Breakpoints(ext::Breakpoints::ZWithBytecode(cmd)));
                }
            }
        }

        Some(Command::Unknown(buf.into_body()))
    }
}
