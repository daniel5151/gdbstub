use super::GdbStub;
use super::core_impl::GdbStubImpl;
use crate::conn::Connection;
use crate::target::Target;
use core::fmt::Display;
use core::fmt::{self};
use core::marker::PhantomData;
use managed::ManagedSlice;

/// An error which may occur when building a [`GdbStub`].
#[derive(Debug)]
pub enum GdbStubBuilderError {
    /// Must provide buffer using `with_packet_buffer` in `#![no_std]` mode.
    MissingPacketBuffer,
    /// Custom packet buffer size is larger than the provided buffer's length.
    PacketBufSizeMismatch,
}

impl Display for GdbStubBuilderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use self::GdbStubBuilderError::*;
        match self {
            MissingPacketBuffer => write!(
                f,
                "Must provide buffer using `with_packet_buffer` in `#![no_std]` mode."
            ),
            PacketBufSizeMismatch => write!(
                f,
                "`packet_buffer_size` is larger than `with_packet_buffer`'s size."
            ),
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for GdbStubBuilderError {}

/// Helper to construct and customize [`GdbStub`].
pub struct GdbStubBuilder<'a, T: Target, C: Connection> {
    conn: C,
    packet_buffer: Option<&'a mut [u8]>,
    packet_buffer_size: Option<usize>,

    _target: PhantomData<T>,
}

impl<'a, T: Target, C: Connection> GdbStubBuilder<'a, T, C> {
    /// Create a new `GdbStubBuilder` using the provided Connection.
    pub fn new(conn: C) -> GdbStubBuilder<'static, T, C> {
        GdbStubBuilder {
            conn,
            packet_buffer: None,
            packet_buffer_size: None,

            _target: PhantomData,
        }
    }

    /// Use a pre-allocated packet buffer (instead of heap-allocating).
    ///
    /// By default, `gdbstub` allocates 4096 bytes, or more if the target has a
    /// particularly large bulk-access register file.
    ///
    /// Picking an appropriate packet buffer size is a bit nuanced. Please
    /// read through the [`packet_buffer_size`] docs when deciding how large
    /// this buffer should be.
    ///
    /// _Note:_ This method is _required_ when the `alloc` feature is disabled!
    ///
    /// [`packet_buffer_size`]: Self::packet_buffer_size
    pub fn with_packet_buffer(mut self, packet_buffer: &'a mut [u8]) -> Self {
        self.packet_buffer = Some(packet_buffer);
        self
    }

    /// Set a hard cap on the size of the packet buffer.
    ///
    /// If you're using a heap-allocated buffer, you usually don't need to call
    /// this: by default, `gdbstub` picks a size that's large enough for the
    /// target.
    ///
    /// **Recommended:** 4096 bytes is usually a safe bet, though there's
    /// nothing wrong with going higher: `gdbserver` and `lldb-server` both
    /// default to 128 KiB.
    ///
    /// When used alongside [`with_packet_buffer`], the provided `size` must be
    /// less than or equal to the length of the packet buffer.
    ///
    /// # What's an appropriate size?
    ///
    /// If you're on a RAM-constrained system and would like to use a smaller
    /// buffer, you _can_ go lower than 4096 bytes... but the minimum will be
    /// determined by the `max()` of:
    ///
    /// 1. the size of your bulk-access register file
    /// 2. the size of the incoming feature-negotiation packet sent by your
    ///    debugger
    ///
    /// ## 1. Packet buffer size as a function of register file size
    ///
    /// First, some context: in order to avoid requiring extra allocations /
    /// scratch-buffers on RAM-constrained systems, `gdbstub` aggressively
    /// de/serializes packets _in-place_ within the packet buffer. Indeed, many
    /// of the `&mut [u8]` slices that are handed to targets are backed by
    /// slices of the packet buffer itself!
    ///
    /// As a worked example, consider a target with N = 4 bytes of registers.
    /// When a debugger **writes** all of them, it sends a `G` packet with
    /// 2N hex digits. The entire packet has to fit in the buffer, before
    /// `gdbstub` "unpacks" those digits in place:
    ///
    /// ```text
    ///            |<--------------- 2N + 5 = 13 bytes --------------->|
    ///            +---+---+---+---+---+---+---+---+---+---+---+---+---+
    /// received:  |'$'|'G'|'7'|'8'|'5'|'6'|'3'|'4'|'1'|'2'|'#'|'e'|'b'|
    ///            +---+---+---+---+---+---+---+---+---+---+---+---+---+
    /// unpacked:  |       | 78| 56| 34| 12|          (unused)         |
    ///            +---+---+---+---+---+---+---+---+---+---+---+---+---+
    ///                    |<-- N bytes -->|
    ///                    passed to `write_registers`
    /// ```
    ///
    /// **Reading** registers doesn't take up as much space. The target fills in
    /// N bytes, which are turned into hex digits one at a time, _while_
    /// they're being sent out. As a result, the outgoing packet itself is
    /// never actually stored anywhere:
    ///
    /// ```text
    ///            +---+---+---+---+---+
    /// received:  |'$'|'g'|'#'|'6'|'7'|
    ///            +---+---+---+---+---+
    /// filled in: | 78| 56| 34| 12|       by `read_registers`
    ///            +---+---+---+---+
    ///            |<-- N bytes -->|
    ///
    /// sent:      $78563412#a4
    /// ```
    ///
    /// Debuggers split up most large transfers (e.g: reading / writing memory,
    /// or fetching `target.xml`) based on the packet size that `gdbstub`
    /// reports. The _bulk register write packet_ (`G`) is the exception:
    /// its size is fixed per-target, and debuggers send it without checking
    /// if it fits.
    ///
    /// As a result, packet buffers must be sized with the following constraints
    /// in mind:
    ///
    /// - There must be enough space for all bulk-access registers (call
    ///   [`Arch::view_size`] to get the exact byte count).
    ///   - e.g: ARMv4T core registers take 68 bytes, whereas an x86-64 CPU with
    ///     AVX-512 has around 2.4 KB of registers.
    /// - If the target doesn't implement [`SingleRegisterAccess`], the buffer
    ///   must be **twice that size plus 5 bytes**.
    ///   - e.g: that AVX-512 CPU would need more than 4096 bytes in this case.
    /// - If the target implements both [`SingleRegisterAccess`] _and_
    ///   [`UnavailableRegisters`], extra space is needed to track unavailable
    ///   registers: one bit per register byte.
    ///
    /// > _Note:_ Why does [`SingleRegisterAccess`] make a difference? Debuggers
    /// > prefer to write registers one at a time using `P` packets, which
    /// > require `SingleRegisterAccess`. Without it, both GDB and LLDB fall
    /// > back to `G` (the bulk write packet shown above), which takes two hex
    /// > digits per byte plus 5 bytes for the `$G` and `#eb` framing.
    ///
    /// As a convenience, `gdbstub` checks these requirements at the start of a
    /// session and returns an error stating the minimum required size if the
    /// buffer is too small.
    ///
    /// If you can't spare that much memory: implementing `SingleRegisterAccess`
    /// cuts the required size in half, and [on-demand registers] don't count
    /// toward the buffer size at all.
    ///
    /// ## 2. Packet buffer size as a function of feature-negotiation packet size
    ///
    /// When debuggers connect, they send a list of all the protocol features
    /// they support. This happens _before_ `gdbstub` has a chance to tell
    /// them how large the packet buffer is, so there's no way for it to
    /// make them send less.
    ///
    /// As a result, it's recommended to have a packet buffer of **at least 512
    /// bytes**.
    ///
    /// As of December 2026, that's about twice as much as what debuggers
    /// actually send... but as new debuggers come out with support for more and
    /// more features, that list will likely keep growing. In other words: **a
    /// buffer that's just large enough for the debuggers of today might be too
    /// small for the ones of tomorrow**, in which case they won't be able to
    /// connect.
    ///
    /// > _Note:_ As a last resort, you can _manually_ tell GDB to leave out
    /// > some features before connecting. (LLDB does not appear to have a
    /// > similar feature at this time.)
    /// >
    /// > ```text
    /// > (gdb) set remote memory-tagging-feature-packet off
    /// > (gdb) set remote thread-options-packet off
    /// > ```
    ///
    /// # Final Comments
    ///
    /// - **If you plan to use LLDB, leave room for a full `G` packet even if
    ///   you implement `SingleRegisterAccess`** (i.e: `2 * view_size() + 5`
    ///   bytes). While LLDB normally writes registers one at a time via `P`, it
    ///   still falls back to a bulk `G` write to restore all registers after
    ///   calling a function on the target (e.g: running `expr foo()`). Because
    ///   GDB never does this, `gdbstub`'s startup check doesn't require the
    ///   extra space - so if your buffer is too small, the session will abort
    ///   with a packet buffer overflow error the moment LLDB sends `G`.
    /// - Small buffers slow down memory transfers since less data fits per
    ///   packet.
    ///
    /// [`Arch::view_size`]: crate::arch::Arch::view_size
    /// [`SingleRegisterAccess`]:
    ///     crate::target::ext::base::single_register_access::SingleRegisterAccess
    /// [`UnavailableRegisters`]:
    ///     crate::target::ext::base::unavailable_registers::UnavailableRegisters
    /// [`with_packet_buffer`]: Self::with_packet_buffer
    /// [on-demand registers]: crate::arch::RegisterTable#on-demand-registers
    // DEVNOTE: these numbers come from `$G<hex>#00` and the initial
    // `$qSupported:<features>#00` packet, whose observed lengths are:
    //
    // - GDB 15.1: 191 bytes
    // - GDB 17.1: 206 bytes
    // - GDB 18.1: 237 bytes
    // - GDB's development branch, as of December 2026: 245 bytes
    // - LLDB's development branch, as of December 2026: 153 bytes
    //
    // To check newer versions, see `remote_query_supported` in GDB's
    // `gdb/remote.c` and `GetRemoteQSupported` in LLDB's
    // `GDBRemoteCommunicationClient.cpp`.
    //
    // The documented minimum is roughly 2x that for headroom.
    //
    // Defaults in other stubs: `gdbserver` uses 131104 bytes (`PBUFSIZ`),
    // `lldb-server` uses 128 KiB. If a stub doesn't advertise `PacketSize`,
    // GDB defaults to 399 bytes (or more if registers don't fit) and LLDB
    // transfers up to 512 bytes of memory at a time. GDB's manual doesn't
    // recommend a size and only mentions in passing that many stubs cap out at
    // 400 bytes.
    pub fn packet_buffer_size(mut self, size: usize) -> Self {
        self.packet_buffer_size = Some(size);
        self
    }

    /// Build the GdbStub, returning an error if something went wrong.
    pub fn build(self) -> Result<GdbStub<'a, T, C>, GdbStubBuilderError> {
        let packet_buffer = match self.packet_buffer {
            Some(buf) => {
                let buf = match self.packet_buffer_size {
                    Some(custom_len) => {
                        if custom_len > buf.len() {
                            return Err(GdbStubBuilderError::PacketBufSizeMismatch);
                        } else {
                            &mut buf[..custom_len]
                        }
                    }
                    None => buf,
                };
                ManagedSlice::Borrowed(buf)
            }
            None => {
                cfg_if::cfg_if! {
                    if #[cfg(feature = "alloc")] {
                        use alloc::vec;
                        // if no size was specified, leave the buffer empty:
                        // `run_state_machine` picks one that fits the target
                        ManagedSlice::Owned(vec![0; self.packet_buffer_size.unwrap_or(0)])
                    } else {
                        return Err(GdbStubBuilderError::MissingPacketBuffer);
                    }
                }
            }
        };

        Ok(GdbStub {
            conn: self.conn,
            packet_buffer,
            inner: GdbStubImpl::new(),
        })
    }
}
