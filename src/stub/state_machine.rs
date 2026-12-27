//! Low-level state-machine interface that underpins [`GdbStub`].
//!
//! If you just want to get up and running quickly and have a thread to spare,
//! you'll probably want to start with [`GdbStub::run_blocking`] instead. This
//! module is for situations where blocking a thread on I/O isn't desirable or
//! isn't possible - e.g: integrating `gdbstub` into an `async`/`await` runtime,
//! an `epoll`/`kqueue` event loop, or a bare-metal `#![no_std]` system driven
//! from interrupt handlers.
//!
//! # Overview
//!
//! [`GdbStub::run_blocking`] is actually just a small wrapper around the API in
//! this module. Where `run_blocking` _pulls_ incoming bytes and target stop
//! events from you via blocking callbacks, [`GdbStubStateMachine`] flips
//! control around: **you** own the event loop, and _push_ incoming bytes and
//! target stop events into the state machine whenever they happen.
//!
//! Because reading from the transport is entirely up to you, you only need to
//! implement the base [`Connection`] trait (which handles _writing_ outgoing
//! packets) - [`ConnectionExt`](crate::conn::ConnectionExt) is not required!
//!
//! ## Getting Started: `&mut` + `StateToken`
//!
//! To enter the state machine, construct a [`GdbStub`] (via `GdbStub::new` or
//! [`GdbStubBuilder`]) and call [`GdbStub::run_state_machine`]:
//!
//! ```rust,ignore
//! let (mut gdb, mut token) = gdb.run_state_machine(&mut target)?;
//! ```
//!
//! `GdbStubStateMachine` is driven **in-place** via `&mut self`, paired with a
//! zero-sized [`StateToken`]:
//!
//! 1. Call [`gdb.state(token)`](GdbStubStateMachine::state) to consume the
//!    [`StateToken`] and get back a [`GdbStubState`] enum borrowing `&mut gdb`.
//! 2. Match on the [`GdbStubState`] variant. Each variant wraps a borrowed
//!    state handle from [`state`] ([`state::Idle`], [`state::Running`],
//!    [`state::CtrlCInterrupt`], [`state::Disconnected`]), exposing _only_ the
//!    methods valid in that state.
//! 3. Call a transition method (e.g: `incoming_data`, `report_stop`,
//!    `interrupt_handled`). It mutates the state machine in-place and hands
//!    back a fresh [`StateToken`] once complete.
//!
//! A couple of important properties fall out of this design:
//!
//! - **Compile-time error / misuse protection:** If a transition returns a
//!   [`GdbStubError`] (or if you drop a [`StopReasonReporter`] without calling
//!   [`done`](StopReasonReporter::done)), no [`StateToken`] is returned. At
//!   that point the protocol stream may be out of sync (e.g: a write failed
//!   mid-packet), so the session is unrecoverable and the compiler prevents you
//!   from driving the stub any further.
//! - **Peeking without transitioning:** If you call `gdb.state(token)` and
//!   realize you aren't ready to perform a transition yet (e.g: an event fired
//!   while the stub is in a different state, or you only wanted to write
//!   console output), call [`no_transition`](GdbStubState::no_transition) on
//!   either the state handle or [`GdbStubState`] itself to reclaim the
//!   [`StateToken`].
//! - **Accessing the connection:** You can call `borrow_conn()` on either
//!   [`GdbStubStateMachine`] directly or on any handle in [`state`] (handy if
//!   your `Connection` also owns the receive side, such as a `TcpStream` or
//!   UART handle).
//!
//! # States and Transitions
//!
//! ```text
//!             GdbStub::run_state_machine()
//!                          │
//!                    ┌─────▼─────┐  incoming_data() (detach / kill)
//!        ┌───────────►   Idle    ├─────────────────────────┐
//!        │           └──┬─────▲──┘                         │
//!        │              │     │                            │
//!        │       resume │     │ report_stop()              │
//!        │       packet │     │ (stopped)                  │
//!        │           ┌──▼─────┴──┐  report_stop()   ┌──────▼───────┐
//!        │           │  Running  ├──────────────────► Disconnected │
//!        │           └──┬─────▲──┘  (exit / term)   └──────┬───────┘
//!        │              │     │                            │
//!        │         0x03 │     │ interrupt_handled()        │
//!        │         byte │     │                            │
//!        │           ┌──▼─────┴───────┐                    │
//!        │           │ CtrlCInterrupt │                    │
//!        │           └────────────────┘                    │
//!        │                                                 │
//!        └─────────────────────────────────────────────────┘
//!                         return_to_idle()
//! ```
//!
//! - **[`GdbStubState::Idle`]** - The target is stopped, and the stub is
//!   waiting for commands from the GDB client.
//!     - Feed incoming bytes one at a time via
//!       [`incoming_data`](state::Idle::incoming_data). Most packets are
//!       handled inline and leave the stub in `Idle`.
//!     - When GDB sends a resume or step command, `gdbstub` calls your target's
//!       `resume` / `step` method - which should be **non-blocking**, simply
//!       recording _how_ the target should run - and transitions to `Running`.
//! - **[`GdbStubState::Running`]** - The target is running (or ready to be
//!   run), and GDB is waiting for a stop reply.
//!     - While in this state, watch for both target stop events _and_ incoming
//!       bytes from the client:
//!         - **Target stopped:** call
//!           [`report_stop`](state::Running::report_stop) to get a
//!           [`StopReasonReporter`]. Simple stop reasons (`done_step`,
//!           `signal`, `exited`, `terminated`) finish immediately and return a
//!           [`StateToken`]. Extended `T`-packet stop reasons (`swbreak`,
//!           `hwbreak`, `watch`, `signal_with_thread`, etc...) let you
//!           optionally attach expedited registers
//!           ([`add_reg`](StopReasonReporter::add_reg)) and/or a core ID
//!           ([`add_core`](StopReasonReporter::add_core)) before finalizing
//!           with [`done`](StopReasonReporter::done).
//!         - **Incoming data:** pass incoming bytes to
//!           [`incoming_data`](state::Running::incoming_data). Don't skip this
//!           while `Running`! This is how `gdbstub` receives Ctrl-C (`0x03`)
//!           interrupts (as well as packet acks when no-ack mode isn't
//!           enabled).
//!     - You can also print arbitrary text to the GDB console while running via
//!       [`console_writer`](state::Running::console_writer) (using
//!       [`output!`](crate::output) / [`outputln!`](crate::outputln) or
//!       [`GdbConsoleWriter::write_raw`]), and then either report a stop or
//!       reclaim the [`StateToken`] via
//!       [`no_transition`](state::Running::no_transition) to stay in `Running`.
//! - **[`GdbStubState::CtrlCInterrupt`]** - The GDB client sent a Ctrl-C
//!   (`0x03`) interrupt request.
//!     - Arrange for your target to pause at its earliest convenience (e.g: set
//!       a flag, send a message to a target thread, halt a core), then call
//!       [`interrupt_handled`](state::CtrlCInterrupt::interrupt_handled).
//!     - _Note:_ `interrupt_handled` does **not** send a stop reply on its own!
//!       It simply transitions back to whatever state the stub was in before
//!       the interrupt (typically `Running`, though a `0x03` byte can also
//!       arrive while `Idle`). Once the target actually stops, report the stop
//!       from `Running` as usual - reporting [`Signal::SIGINT`] is a sensible
//!       default.
//! - **[`GdbStubState::Disconnected`]** - The debugging session has ended
//!   (either the client detached/killed, or the target exited/terminated).
//!     - Call [`get_reason`](state::Disconnected::get_reason) to inspect the
//!       [`DisconnectReason`].
//!     - Normally you exit your event loop here. If you want to keep serving
//!       the same connection - e.g: when using [`ExtendedMode`] (`target
//!       extended-remote`), where the connection outlives individual processes,
//!       or on a persistent UART - call
//!       [`return_to_idle`](state::Disconnected::return_to_idle) to re-enter
//!       `Idle`.
//!
//! # Examples
//!
//! ## Basic Event Loop (`#![no_std]` / Polling)
//!
//! This example shows a minimal synchronous event loop using a stack-allocated
//! packet buffer (so it works without `alloc` or `std`). Notice that the
//! target runs inline with the loop, so `CtrlCInterrupt` simply sets a flag
//! that is checked on the next `Running` iteration:
//!
//! ```rust
//! # gdbstub::__doctest_target!(struct MyTarget { ctrl_c_pending: bool });
//! # enum RunEvent {
//! #     IncomingData(u8),
//! #     SwBreak,
//! #     DoneStep,
//! #     Exited(u8),
//! # }
//! # impl MyTarget {
//! #     fn run(&mut self, mut poll_rx: impl FnMut() -> Option<u8>) -> RunEvent {
//! #         let _ = poll_rx();
//! #         RunEvent::DoneStep
//! #     }
//! # }
//! # struct MyConn;
//! # impl Connection for MyConn {
//! #     type Error = ();
//! #     fn write(&mut self, _byte: u8) -> Result<(), ()> { Ok(()) }
//! #     fn flush(&mut self) -> Result<(), ()> { Ok(()) }
//! # }
//! # impl MyConn {
//! #     fn read_byte(&mut self) -> Option<u8> { Some(0) }
//! #     fn try_read_byte(&mut self) -> Option<u8> { None }
//! # }
//! use gdbstub::common::Signal;
//! use gdbstub::conn::Connection;
//! use gdbstub::stub::state_machine::GdbStubState;
//! use gdbstub::stub::{DisconnectReason, GdbStubBuilder, GdbStubError};
//!
//! fn run_gdb(
//!     mut target: MyTarget,
//!     conn: MyConn,
//! ) -> Result<DisconnectReason, GdbStubError<&'static str, ()>> {
//!     // With the `alloc` feature enabled, you can use `GdbStub::new(conn)` instead.
//!     let mut buf = [0u8; 4096];
//!     let gdb = GdbStubBuilder::new(conn)
//!         .with_packet_buffer(&mut buf)
//!         .build()
//!         .expect("packet buffer was provided");
//!
//!     let (mut gdb, mut token) = gdb.run_state_machine(&mut target)?;
//!
//!     let reason = loop {
//!         token = match gdb.state(token) {
//!             GdbStubState::Idle(mut gdb) => {
//!                 // Wait for the next byte from the GDB client.
//!                 let Some(byte) = gdb.borrow_conn().read_byte() else {
//!                     break DisconnectReason::Disconnect;
//!                 };
//!                 gdb.incoming_data(&mut target, byte)?
//!             }
//!
//!             GdbStubState::Running(gdb) if target.ctrl_c_pending => {
//!                 target.ctrl_c_pending = false;
//!                 gdb.report_stop(&mut target).signal(Signal::SIGINT)?
//!             }
//!
//!             GdbStubState::Running(mut gdb) => {
//!                 // Run the target until it stops or a byte arrives over the connection.
//!                 let event = {
//!                     let conn = gdb.borrow_conn();
//!                     target.run(|| conn.try_read_byte())
//!                 };
//!                 match event {
//!                     RunEvent::IncomingData(byte) => gdb.incoming_data(&mut target, byte)?,
//!                     RunEvent::SwBreak => gdb.report_stop(&mut target).swbreak(())?.done()?,
//!                     RunEvent::DoneStep => gdb.report_stop(&mut target).done_step()?,
//!                     RunEvent::Exited(code) => gdb.report_stop(&mut target).exited(code)?,
//!                 }
//!             }
//!
//!             GdbStubState::CtrlCInterrupt(gdb) => {
//!                 // Target runs inline in this loop, so it's already paused here.
//!                 // Set a flag and immediately report SIGINT on the next iteration.
//!                 target.ctrl_c_pending = true;
//!                 gdb.interrupt_handled()
//!             }
//!
//!             GdbStubState::Disconnected(gdb) => {
//!                 // If implementing `ExtendedMode` (or reusing a persistent transport),
//!                 // you could call `gdb.return_to_idle()` here instead of breaking.
//!                 break gdb.get_reason();
//!             }
//!         };
//!     };
//!
//!     Ok(reason)
//! }
//! ```
//!
//! ## Interrupt Handlers / Callback-Driven Systems
//!
//! If you don't own a single top-level loop - e.g: on an embedded system where
//! bytes arrive in a UART RX interrupt and breakpoints fire in a debug
//! exception handler - store [`GdbStubStateMachine`] in place alongside an
//! `Option<StateToken>`.
//!
//! Each handler `.take()`s the [`StateToken`], drives the state machine, and
//! puts the returned token back. If an error occurs, the `Option` stays `None`
//! and future callbacks safely no-op. When an event doesn't apply to the
//! current state, reclaim the token via [`no_transition`](GdbStubState::no_transition):
//!
//! ```rust
//! # use gdbstub::conn::Connection;
//! # gdbstub::__doctest_target!(struct MyTarget;);
//! # impl MyTarget {
//! #     fn halt(&mut self) {}
//! # }
//! # struct UartConn;
//! # impl Connection for UartConn {
//! #     type Error = ();
//! #     fn write(&mut self, _byte: u8) -> Result<(), ()> { Ok(()) }
//! #     fn flush(&mut self) -> Result<(), ()> { Ok(()) }
//! # }
//! use gdbstub::stub::state_machine::{GdbStubState, GdbStubStateMachine, StateToken};
//! use gdbstub::stub::{GdbStub, GdbStubError};
//!
//! struct GdbHandler<'a> {
//!     gdb: GdbStubStateMachine<'a, MyTarget, UartConn>,
//!     token: Option<StateToken>,
//! }
//!
//! impl<'a> GdbHandler<'a> {
//!     fn new(
//!         stub: GdbStub<'a, MyTarget, UartConn>,
//!         target: &mut MyTarget,
//!     ) -> Result<Self, GdbStubError<&'static str, ()>> {
//!         let (gdb, token) = stub.run_state_machine(target)?;
//!         Ok(Self {
//!             gdb,
//!             token: Some(token),
//!         })
//!     }
//!
//!     /// Called whenever a byte arrives over UART.
//!     fn on_uart_rx(
//!         &mut self,
//!         target: &mut MyTarget,
//!         byte: u8,
//!     ) -> Result<(), GdbStubError<&'static str, ()>> {
//!         // If a previous call returned `Err`, the token was dropped and we stop
//!         // driving the state machine.
//!         let Some(token) = self.token.take() else {
//!             return Ok(());
//!         };
//!
//!         let token = match self.gdb.state(token) {
//!             GdbStubState::Idle(gdb) => gdb.incoming_data(target, byte)?,
//!             GdbStubState::Running(gdb) => gdb.incoming_data(target, byte)?,
//!             // Reclaim the token without transitioning if the session ended.
//!             other => other.no_transition(),
//!         };
//!
//!         // `incoming_data` may have transitioned into `CtrlCInterrupt`, so
//!         // handle it immediately rather than waiting for the next callback.
//!         let token = match self.gdb.state(token) {
//!             GdbStubState::CtrlCInterrupt(gdb) => {
//!                 target.halt();
//!                 gdb.interrupt_handled()
//!             }
//!             // You could also match `Disconnected` here to inspect
//!             // `gdb.get_reason()` or call `gdb.return_to_idle()` immediately.
//!             other => other.no_transition(),
//!         };
//!
//!         self.token = Some(token);
//!         Ok(())
//!     }
//!
//!     /// Called from the debug exception handler when a software breakpoint hits.
//!     fn on_swbreak(
//!         &mut self,
//!         target: &mut MyTarget,
//!     ) -> Result<(), GdbStubError<&'static str, ()>> {
//!         let Some(token) = self.token.take() else {
//!             return Ok(());
//!         };
//!
//!         let token = match self.gdb.state(token) {
//!             GdbStubState::Running(gdb) => gdb.report_stop(target).swbreak(())?.done()?,
//!             other => other.no_transition(),
//!         };
//!
//!         self.token = Some(token);
//!         Ok(())
//!     }
//! }
//! ```
//!
//! ## Integrating with `async`/`await`
//!
//! [`Connection::write`] and [`Connection::flush`] are synchronous, whereas
//! async transports (like `tokio::net::TcpStream`) expect you to `.await`
//! writes.
//!
//! The cleanest way to bridge the two is to split your async transport into a
//! read half and write half, give `gdbstub` a lightweight [`Connection`] backed
//! by a `Vec<u8>` (or fixed buffer), and flush any buffered outbound bytes
//! asynchronously after each transition. Because `gdbstub` never reads during a
//! transition, this never blocks the executor - and as a bonus, coalesces each
//! outgoing packet into a single async write:
//!
//! ```rust
//! # gdbstub::__doctest_target!(struct MyTarget;);
//! # impl MyTarget {
//! #     fn request_stop(&mut self) {}
//! # }
//! # struct AsyncRx;
//! # impl AsyncRx {
//! #     async fn read_byte(&mut self) -> std::io::Result<u8> { Ok(0) }
//! # }
//! # struct AsyncTx;
//! # impl AsyncTx {
//! #     async fn write_all(&mut self, _buf: &[u8]) -> std::io::Result<()> { Ok(()) }
//! # }
//! # struct TargetStops;
//! # enum AsyncEvent {
//! #     Rx(u8),
//! #     Stop(Signal),
//! # }
//! # async fn select_rx_or_stop(_rx: &mut AsyncRx, _stops: &mut TargetStops) -> std::io::Result<AsyncEvent> {
//! #     Ok(AsyncEvent::Stop(Signal::SIGINT))
//! # }
//! use core::convert::Infallible;
//! use gdbstub::common::Signal;
//! use gdbstub::conn::Connection;
//! use gdbstub::stub::state_machine::GdbStubState;
//! use gdbstub::stub::{DisconnectReason, GdbStub};
//!
//! /// Synchronous `Connection` that buffers outgoing packets for async flushing.
//! struct BufferedConn(Vec<u8>);
//!
//! impl Connection for BufferedConn {
//!     type Error = Infallible;
//!
//!     fn write(&mut self, byte: u8) -> Result<(), Self::Error> {
//!         self.0.push(byte);
//!         Ok(())
//!     }
//!
//!     fn write_all(&mut self, buf: &[u8]) -> Result<(), Self::Error> {
//!         self.0.extend_from_slice(buf);
//!         Ok(())
//!     }
//!
//!     fn flush(&mut self) -> Result<(), Self::Error> {
//!         Ok(())
//!     }
//! }
//!
//! async fn run_gdb_async(
//!     mut target: MyTarget,
//!     mut rx: AsyncRx,
//!     mut tx: AsyncTx,
//!     mut target_stops: TargetStops,
//! ) -> Result<DisconnectReason, Box<dyn std::error::Error>> {
//!     let gdb = GdbStub::new(BufferedConn(Vec::new()));
//!     let (mut gdb, mut token) = gdb.run_state_machine(&mut target)?;
//!
//!     let reason = loop {
//!         token = match gdb.state(token) {
//!             GdbStubState::Idle(gdb) => {
//!                 let byte = rx.read_byte().await?;
//!                 gdb.incoming_data(&mut target, byte)?
//!             }
//!
//!             GdbStubState::Running(gdb) => {
//!                 // e.g: using `tokio::select!` or `futures::select!` to race
//!                 // incoming bytes against target stop events.
//!                 match select_rx_or_stop(&mut rx, &mut target_stops).await? {
//!                     AsyncEvent::Rx(byte) => gdb.incoming_data(&mut target, byte)?,
//!                     AsyncEvent::Stop(sig) => gdb.report_stop(&mut target).signal(sig)?,
//!                 }
//!             }
//!
//!             GdbStubState::CtrlCInterrupt(gdb) => {
//!                 target.request_stop();
//!                 gdb.interrupt_handled()
//!             }
//!
//!             GdbStubState::Disconnected(gdb) => break gdb.get_reason(),
//!         };
//!
//!         // Flush any response packets queued during the transition above.
//!         // Note that this also runs right before the next iteration observes
//!         // `Disconnected`, so final replies (like `OK` on detach) aren't lost.
//!         let pending = &mut gdb.borrow_conn().0;
//!         if !pending.is_empty() {
//!             tx.write_all(pending).await?;
//!             pending.clear();
//!         }
//!     };
//!
//!     Ok(reason)
//! }
//! ```
//!
//! # Further Reference
//!
//! For complete, working code using this API, check out:
//!
//! - The implementation of [`GdbStub::run_blocking`] (a concise blocking driver
//!   built directly on `GdbStubStateMachine`)
//! - The in-tree [`example_no_std`](https://github.com/daniel5151/gdbstub/tree/master/example_no_std)
//!   example
//! - Real-world projects listed in the [`gdbstub` README](https://github.com/daniel5151/gdbstub#real-world-examples)
//!   (including async VMMs and `#![no_std]` OS kernels)
//!
//! [`ExtendedMode`]: crate::target::ext::extended_mode::ExtendedMode
//! [`GdbStub::run_blocking`]: super::GdbStub::run_blocking
//! [`GdbStub::run_state_machine`]: super::GdbStub::run_state_machine
//! [`GdbStubBuilder`]: super::GdbStubBuilder

use super::DisconnectReason;
use super::GdbStub;
use super::core_impl::GdbStubImpl;
use super::core_impl::State;
use crate::arch::Arch;
use crate::arch::RegId;
use crate::common::Signal;
use crate::conn::Connection;
use crate::protocol::Packet;
use crate::protocol::ResponseWriter;
use crate::protocol::recv_packet::RecvPacketStateMachine;
use crate::stub::error::GdbStubError;
use crate::stub::error::InternalError;
use crate::target::Target;
use crate::target::ext::base::reverse_exec::ReplayLogPosition;
use crate::target::ext::breakpoints::WatchKind;
use crate::target::ext::catch_syscalls::CatchSyscallPosition;
use managed::ManagedSlice;

/// State-machine interface to [`GdbStub`].
///
/// Driven in-place via `&mut self` alongside a [`StateToken`] - call
/// [`state`](Self::state) to inspect the current state and access the
/// operations valid in that state.
///
/// See the [module level documentation](self) for a full walkthrough and
/// examples.
// DEVNOTE: `GdbStubStateMachine` is intentionally driven via `&mut self` + a
// zero-sized `StateToken`, rather than consuming and returning `self` on every
// method call. Consuming `self` forced LLVM to memcpy the entire state machine
// struct on every single received byte, inflating both binary size and stack
// usage significantly.
pub struct GdbStubStateMachine<'a, T, C>
where
    T: Target,
    C: Connection,
{
    conn: C,
    packet_buffer: ManagedSlice<'a, u8>,
    recv_packet: RecvPacketStateMachine,
    inner: GdbStubImpl<T, C>,
    state: CurrentState,
}

#[derive(Clone, Copy, Debug)]
enum CurrentState {
    Idle,
    Running,
    CtrlCInterrupt { from_idle: bool },
    Disconnected(DisconnectReason),
}

impl CurrentState {
    #[inline(always)]
    fn transition(&mut self, state: CurrentState) {
        log::trace!("transition: {:?} --> {:?}", self, state);
        *self = state;
    }
}

/// Zero-sized token required to drive a [`GdbStubStateMachine`].
///
/// Obtained alongside the state machine from [`GdbStub::run_state_machine`], a
/// `StateToken` is consumed by [`GdbStubStateMachine::state`] and returned once
/// a state transition completes. This enforces typestate invariants at compile
/// time: if a transition fails with an error, or is abandoned mid-way (e.g:
/// forgetting to call [`StopReasonReporter::done`]), no token is returned,
/// preventing further invalid calls.
///
/// If you inspect the state via [`GdbStubStateMachine::state`] and decide not
/// to perform a transition yet, call `no_transition()` on the state handle (or
/// on [`GdbStubState`] itself) to reclaim the `StateToken`.
// NOTE: do NOT derive `Clone`, `Copy`, or `Default`!
//
// DEVNOTE: this isn't 100% bulletproof — nothing ties a `StateToken` to the
// specific `GdbStubStateMachine` instance it came from, so creating a second
// throwaway stub would technically let you forge a token. Since the actual
// state lives inside `GdbStubStateMachine`, the worst consequence is driving a
// stub past an error or incomplete stop report.
//
// Closing that loophole isn't practical here: parameterizing `StateToken<T, C>`
// wouldn't distinguish two stubs of the same type; lifetime branding requires
// confining execution to a closure (a non-starter for interrupt handlers); and
// runtime ID checks cost code size while losing compile-time enforcement. In
// practice, `StateToken` catches honest mistakes cleanly at zero runtime cost.
#[derive(Debug)]
#[must_use = "the state machine cannot be driven without its `StateToken`"]
pub struct StateToken(());

/// The current state of a [`GdbStubStateMachine`].
#[must_use = "perform a transition or call `no_transition` to reclaim the `StateToken`"]
pub enum GdbStubState<'sm, 'a, T, C>
where
    T: Target,
    C: Connection,
{
    /// The target is completely stopped, and the GDB stub is waiting for
    /// additional input.
    Idle(state::Idle<'sm, 'a, T, C>),
    /// The target is currently running, and the GDB client is waiting for
    /// the target to report a stop reason.
    ///
    /// Note that the client may still send packets to the target
    /// (e.g: to trigger a Ctrl-C interrupt).
    Running(state::Running<'sm, 'a, T, C>),
    /// The GDB client has sent a Ctrl-C interrupt to the target.
    CtrlCInterrupt(state::CtrlCInterrupt<'sm, 'a, T, C>),
    /// The GDB client has disconnected.
    Disconnected(state::Disconnected<'sm, 'a, T, C>),
}

impl<T, C> GdbStubState<'_, '_, T, C>
where
    T: Target,
    C: Connection,
{
    /// Reclaim the [`StateToken`] without performing a state transition.
    pub fn no_transition(self) -> StateToken {
        StateToken(())
    }
}

/// Reclaim the [`StateToken`] without performing a state transition.
impl<T, C> From<GdbStubState<'_, '_, T, C>> for StateToken
where
    T: Target,
    C: Connection,
{
    fn from(state: GdbStubState<'_, '_, T, C>) -> StateToken {
        state.no_transition()
    }
}

/// Borrowed state-specific handles returned inside the variants of
/// [`GdbStubState`].
///
/// Each handle exposes only the methods valid while the [`GdbStubStateMachine`]
/// is in that state, along with `borrow_conn` and `no_transition` (to reclaim
/// the [`StateToken`] without performing a transition).
pub mod state {
    use super::*;

    /// Borrowed handle to a [`GdbStubStateMachine`] in the `Idle` state.
    #[must_use = "perform a transition or call `no_transition` to reclaim the `StateToken`"]
    pub struct Idle<'sm, 'a, T: Target, C: Connection> {
        pub(super) i: &'sm mut GdbStubStateMachine<'a, T, C>,
    }

    /// Borrowed handle to a [`GdbStubStateMachine`] in the `Running` state.
    #[must_use = "perform a transition or call `no_transition` to reclaim the `StateToken`"]
    pub struct Running<'sm, 'a, T: Target, C: Connection> {
        pub(super) i: &'sm mut GdbStubStateMachine<'a, T, C>,
    }

    /// Borrowed handle to a [`GdbStubStateMachine`] in the `CtrlCInterrupt`
    /// state.
    #[must_use = "perform a transition or call `no_transition` to reclaim the `StateToken`"]
    pub struct CtrlCInterrupt<'sm, 'a, T: Target, C: Connection> {
        pub(super) i: &'sm mut GdbStubStateMachine<'a, T, C>,
        pub(super) from_idle: bool,
    }

    /// Borrowed handle to a [`GdbStubStateMachine`] in the `Disconnected`
    /// state.
    #[must_use = "perform a transition or call `no_transition` to reclaim the `StateToken`"]
    pub struct Disconnected<'sm, 'a, T: Target, C: Connection> {
        pub(super) i: &'sm mut GdbStubStateMachine<'a, T, C>,
        pub(super) reason: DisconnectReason,
    }
}

impl<'a, T, C> GdbStubStateMachine<'a, T, C>
where
    T: Target,
    C: Connection,
{
    /// Internal entrypoint into the state machine.
    pub(crate) fn from_plain_gdbstub(
        stub: GdbStub<'a, T, C>,
    ) -> (GdbStubStateMachine<'a, T, C>, StateToken) {
        let gdb = GdbStubStateMachine {
            conn: stub.conn,
            packet_buffer: stub.packet_buffer,
            recv_packet: RecvPacketStateMachine::new(),
            inner: stub.inner,
            state: CurrentState::Idle,
        };
        (gdb, StateToken(()))
    }

    /// Borrow the state machine in its current state, exposing only the methods
    /// valid for that state.
    pub fn state(&mut self, token: StateToken) -> GdbStubState<'_, 'a, T, C> {
        let StateToken(()) = token;
        match self.state {
            CurrentState::Idle => GdbStubState::Idle(state::Idle { i: self }),
            CurrentState::Running => GdbStubState::Running(state::Running { i: self }),
            CurrentState::CtrlCInterrupt { from_idle } => {
                GdbStubState::CtrlCInterrupt(state::CtrlCInterrupt { i: self, from_idle })
            }
            CurrentState::Disconnected(reason) => {
                GdbStubState::Disconnected(state::Disconnected { i: self, reason })
            }
        }
    }

    /// Return a mutable reference to the underlying connection.
    pub fn borrow_conn(&mut self) -> &mut C {
        &mut self.conn
    }

    /// Shared incoming-byte handler for the `Idle` and `Running` states.
    fn incoming_data(
        &mut self,
        target: &mut T,
        byte: u8,
    ) -> Result<StateToken, GdbStubError<T::Error, C::Error>> {
        let Some(packet) = self.recv_packet.pump(&mut self.packet_buffer, byte)? else {
            return Ok(StateToken(()));
        };

        let packet = Packet::new(packet).map_err(InternalError::PacketParse)?;
        let state = match self.inner.handle_packet(target, &mut self.conn, packet)? {
            State::Pump => return Ok(StateToken(())),
            State::Disconnect(reason) => CurrentState::Disconnected(reason),
            State::DoResume => CurrentState::Running,
            State::CtrlCInterrupt => CurrentState::CtrlCInterrupt {
                from_idle: matches!(self.state, CurrentState::Idle),
            },
        };
        self.state.transition(state);
        Ok(StateToken(()))
    }
}

macro_rules! impl_state_common {
    ($State:ident) => {
        /// Reclaim the [`StateToken`] without performing a state transition.
        impl<T, C> From<state::$State<'_, '_, T, C>> for StateToken
        where
            T: Target,
            C: Connection,
        {
            fn from(state: state::$State<'_, '_, T, C>) -> StateToken {
                state.no_transition()
            }
        }

        impl<'a, T, C> state::$State<'_, 'a, T, C>
        where
            T: Target,
            C: Connection,
        {
            /// Return a mutable reference to the underlying connection.
            pub fn borrow_conn(&mut self) -> &mut C {
                &mut self.i.conn
            }

            /// Reclaim the [`StateToken`] without performing a state
            /// transition.
            pub fn no_transition(self) -> StateToken {
                StateToken(())
            }
        }
    };
}

impl_state_common!(Idle);
impl_state_common!(Running);
impl_state_common!(CtrlCInterrupt);
impl_state_common!(Disconnected);

/// Methods which can only be called from the [`GdbStubState::Idle`]
/// state.
impl<'a, T, C> state::Idle<'_, 'a, T, C>
where
    T: Target,
    C: Connection,
{
    /// Pass a byte to the GDB stub.
    pub fn incoming_data(
        self,
        target: &mut T,
        byte: u8,
    ) -> Result<StateToken, GdbStubError<T::Error, C::Error>> {
        self.i.incoming_data(target, byte)
    }
}

/// A helper that enforces protocol-level constraints related to reporting
/// stop-reasons.
#[must_use = "the stop reason isn't fully reported until calling `done`"]
pub struct StopReasonReporter<'sm, 't, T, C, const USING_T_PACKET: bool, const CAN_ADD_CORE: bool>
where
    T: Target,
    C: Connection,
{
    target: &'t mut T,
    res: ResponseWriter<'sm, C>,
    inner: &'sm mut GdbStubImpl<T, C>,
    state: &'sm mut CurrentState,
}

impl<'sm, 't, T, C, const USING_T_PACKET: bool, const CAN_ADD_CORE: bool>
    StopReasonReporter<'sm, 't, T, C, USING_T_PACKET, CAN_ADD_CORE>
where
    T: Target,
    C: Connection,
{
    /// Obtain a mutable handle to the `target`
    pub fn borrow_target<'b: 't>(&'b mut self) -> &'t T {
        self.target
    }

    /// Flush the stop reply packet and transition to the specified state.
    fn finish(self, state: CurrentState) -> Result<StateToken, GdbStubError<T::Error, C::Error>> {
        self.res.flush().map_err(InternalError::from)?;
        self.state.transition(state);
        Ok(StateToken(()))
    }

    /// Update the reporter's const-generic protocol state flags.
    fn convert<const T_PACKET: bool, const ADD_CORE: bool>(
        self,
    ) -> StopReasonReporter<'sm, 't, T, C, T_PACKET, ADD_CORE> {
        StopReasonReporter {
            target: self.target,
            res: self.res,
            inner: self.inner,
            state: self.state,
        }
    }
}

impl<'sm, 't, T, C, const CAN_ADD_CORE: bool> StopReasonReporter<'sm, 't, T, C, true, CAN_ADD_CORE>
where
    T: Target,
    C: Connection,
{
    /// Finalize the stop reply packet, and transition the state machine into
    /// the Idle state.
    pub fn done(self) -> Result<StateToken, GdbStubError<T::Error, C::Error>> {
        self.finish(CurrentState::Idle)
    }

    /// Include an expedited register value in the stop reply packet.
    ///
    /// Including these registers is entirely optional*, but can be a useful way
    /// to reduce round trip latency.
    ///
    /// **Note:** In order to use this method, the Target's [`Arch`]
    /// implementation MUST implement a valid [`RegId::to_raw_id`]
    /// implementation. If the method is unimplemented, `gdbstub` will report an
    /// error.
    ///
    /// The iterator yields `(register_number, value_bytes)` pairs that are
    /// written as expedited registers in the T-packet. Values should be in
    /// target byte order (typically little-endian).
    ///
    /// \* Though there are known instances where a particular client + arch
    /// combo may _require_ including one or more registers inline with the stop
    /// reply packet. e.g: WASM on LLDB requires reporting the PC.
    ///
    /// [`RegId::to_raw_id`]: crate::arch::RegId::to_raw_id
    pub fn add_reg(
        mut self,
        reg_id: <<T as Target>::Arch as Arch>::RegId,
        value: &[u8],
    ) -> Result<Self, GdbStubError<T::Error, C::Error>> {
        let reg = reg_id.to_raw_id().ok_or(InternalError::MissingToRawId)?;
        self.res.write_num(reg);
        self.res.write_str(":");
        self.res.write_hex_buf(value);
        self.res.write_str(";");

        Ok(self.convert())
    }
}

impl<'sm, 't, T, C> StopReasonReporter<'sm, 't, T, C, true, true>
where
    T: Target,
    C: Connection,
{
    /// Include metadata about what "core" the stop event was detected on.
    ///
    /// This can only be called once.
    pub fn add_core(
        mut self,
        core: usize,
    ) -> Result<StopReasonReporter<'sm, 't, T, C, true, false>, GdbStubError<T::Error, C::Error>>
    {
        self.res.write_str("core:");
        self.res.write_num(core);
        self.res.write_str(";");

        Ok(self.convert())
    }
}

// DEVNOTE: for certain stop reasons, it's possible to add a `Target` bound that
// restricts calling the stop reason method entirely if the corresponding IDET
// hasn't been implemented.
//
// This is a nice UX trick, but it is _not_ a bulletproof way to enforce
// protocol invariants.
//
// i.e: a `Target` is well within it's right to _dynamically_ toggle an IDET on
// or off (via `supports_*`), which means downstream runtime checks (in the
// `finish_*` methods) are still required.
impl<'sm, 't, T, C, const CAN_ADD_CORE: bool> StopReasonReporter<'sm, 't, T, C, false, CAN_ADD_CORE>
where
    T: Target,
    C: Connection,
{
    // ---- Stop Reasons that DO NOT use the T packet ---- //

    /// Completed the single-step request.
    ///
    /// This stop reason immediately resolves, bypassing [`StopReasonReporter`]
    /// and transitioning the state machine into the Idle state.
    pub fn done_step(mut self) -> Result<StateToken, GdbStubError<T::Error, C::Error>> {
        self.inner.finish_done_step(&mut self.res);
        self.finish(CurrentState::Idle)
    }

    /// The process terminated with the specified signal number.
    ///
    /// This stop reason immediately resolves, bypassing [`StopReasonReporter`]
    /// and transitioning the state machine into the Disconnected state.
    pub fn terminated(
        mut self,
        signal: Signal,
    ) -> Result<StateToken, GdbStubError<T::Error, C::Error>> {
        self.inner.finish_terminated(&mut self.res, signal);
        self.finish(CurrentState::Disconnected(
            DisconnectReason::TargetTerminated(signal),
        ))
    }

    /// The process exited with the specified exit status code.
    ///
    /// This stop reason immediately resolves, bypassing [`StopReasonReporter`]
    /// and transitioning the state machine into the Disconnected state.
    pub fn exited(mut self, code: u8) -> Result<StateToken, GdbStubError<T::Error, C::Error>> {
        self.inner.finish_exited(&mut self.res, code);
        self.finish(CurrentState::Disconnected(DisconnectReason::TargetExited(
            code,
        )))
    }

    /// The program received a signal.
    ///
    /// This stop reason immediately resolves, bypassing [`StopReasonReporter`]
    /// and transitioning the state machine into the Idle state.
    pub fn signal(
        mut self,
        signal: Signal,
    ) -> Result<StateToken, GdbStubError<T::Error, C::Error>> {
        self.inner.finish_signal(&mut self.res, signal);
        self.finish(CurrentState::Idle)
    }

    // ---- Stop Reasons that DO use the T packet ---- //

    /// A specific thread received a signal.
    pub fn signal_with_thread(
        mut self,
        signal: Signal,
        tid: T::Tid,
    ) -> Result<StopReasonReporter<'sm, 't, T, C, true, true>, GdbStubError<T::Error, C::Error>>
    {
        self.inner
            .finish_signal_with_thread(&mut self.res, self.target, tid, signal)?;

        Ok(self.convert())
    }

    /// A thread hit a software breakpoint (e.g. due to a trap instruction).
    ///
    /// Requires: [`SwBreakpoint`].
    ///
    /// NOTE: This does not necessarily have to be a breakpoint configured by
    /// the client/user of the current GDB session.
    ///
    /// [`SwBreakpoint`]: crate::target::ext::breakpoints::SwBreakpoint
    pub fn swbreak(
        mut self,
        tid: T::Tid,
    ) -> Result<StopReasonReporter<'sm, 't, T, C, true, true>, GdbStubError<T::Error, C::Error>>
    where
        // DEVNOTE: see DEVNOTE above (on the `impl` block itself) for info on this type bound
        T: crate::target::ext::breakpoints::SwBreakpoint,
    {
        self.inner.finish_swbreak(&mut self.res, self.target, tid)?;

        Ok(self.convert())
    }

    /// A thread hit a hardware breakpoint.
    ///
    /// Requires: [`HwBreakpoint`].
    ///
    /// [`HwBreakpoint`]: crate::target::ext::breakpoints::HwBreakpoint
    pub fn hwbreak(
        mut self,
        tid: T::Tid,
    ) -> Result<StopReasonReporter<'sm, 't, T, C, true, true>, GdbStubError<T::Error, C::Error>>
    where
        // DEVNOTE: see DEVNOTE above (on the `impl` block itself) for info on this type bound
        T: crate::target::ext::breakpoints::HwBreakpoint,
    {
        self.inner.finish_hwbreak(&mut self.res, self.target, tid)?;

        Ok(self.convert())
    }

    /// A thread hit a watchpoint.
    ///
    /// Requires: [`HwWatchpoint`].
    ///
    /// [`HwWatchpoint`]: crate::target::ext::breakpoints::HwWatchpoint
    pub fn watch(
        mut self,
        tid: T::Tid,
        kind: WatchKind,
        addr: <<T as Target>::Arch as Arch>::Usize,
    ) -> Result<StopReasonReporter<'sm, 't, T, C, true, true>, GdbStubError<T::Error, C::Error>>
    where
        // DEVNOTE: see DEVNOTE above (on the `impl` block itself) for info on this type bound
        T: crate::target::ext::breakpoints::HwWatchpoint,
    {
        self.inner
            .finish_watch(&mut self.res, self.target, tid, kind, addr)?;

        Ok(self.convert())
    }

    /// The program has reached the end of the logged replay events.
    ///
    /// Requires: [`ReverseCont`] or [`ReverseStep`].
    ///
    /// This is used for GDB's reverse execution. When playing back a recording,
    /// you may hit the end of the buffer of recorded events, and as such no
    /// further execution can be done. This stop reason tells GDB that this has
    /// occurred.
    ///
    /// [`ReverseCont`]: crate::target::ext::base::reverse_exec::ReverseCont
    /// [`ReverseStep`]: crate::target::ext::base::reverse_exec::ReverseStep
    pub fn replay_log(
        mut self,
        tid: Option<T::Tid>,
        pos: ReplayLogPosition,
    ) -> Result<StopReasonReporter<'sm, 't, T, C, true, true>, GdbStubError<T::Error, C::Error>>
    {
        self.inner
            .finish_replay_log(&mut self.res, self.target, tid, pos)?;

        Ok(self.convert())
    }

    /// The program has reached a syscall entry or return location.
    ///
    /// Requires: [`CatchSyscalls`].
    ///
    /// [`CatchSyscalls`]: crate::target::ext::catch_syscalls::CatchSyscalls
    pub fn catch_syscall(
        mut self,
        tid: Option<T::Tid>,
        number: <<T as Target>::Arch as Arch>::Usize,
        position: CatchSyscallPosition,
    ) -> Result<StopReasonReporter<'sm, 't, T, C, true, true>, GdbStubError<T::Error, C::Error>>
    where
        // DEVNOTE: see DEVNOTE above (on the `impl` block itself) for info on this type bound
        T: crate::target::ext::catch_syscalls::CatchSyscalls,
    {
        self.inner
            .finish_catch_syscall(&mut self.res, self.target, tid, number, position)?;

        Ok(self.convert())
    }

    /// A thread hit a specific library event.
    ///
    /// This stop reason indicates that loaded libraries have changed. The
    /// debugger should fetch a new list of loaded libraries.
    pub fn library(
        mut self,
        tid: T::Tid,
    ) -> Result<StopReasonReporter<'sm, 't, T, C, true, true>, GdbStubError<T::Error, C::Error>>
    {
        self.inner.finish_library(&mut self.res, self.target, tid)?;

        Ok(self.convert())
    }

    /// A thread created a new process via fork.
    ///
    /// This indicates that a fork system call was executed, creating a new
    /// child process.
    ///
    /// Requires: [`Target::use_fork_stop_reason`].
    pub fn fork(
        mut self,
        cur_tid: T::Tid,
        new_tid: T::Tid,
    ) -> Result<StopReasonReporter<'sm, 't, T, C, true, true>, GdbStubError<T::Error, C::Error>>
    {
        self.inner
            .finish_fork(&mut self.res, self.target, cur_tid, new_tid)?;

        Ok(self.convert())
    }

    /// A thread created a new process via vfork.
    ///
    /// This indicates that a vfork system call was executed, creating a new
    /// child process.
    ///
    /// Similar to Fork, but the parent process is suspended until the child
    /// calls exec or exits, as the parent and child temporarily share the
    /// same address space.
    ///
    /// Requires: [`Target::use_vfork_stop_reason`].
    pub fn vfork(
        mut self,
        cur_tid: T::Tid,
        new_tid: T::Tid,
    ) -> Result<StopReasonReporter<'sm, 't, T, C, true, true>, GdbStubError<T::Error, C::Error>>
    {
        self.inner
            .finish_vfork(&mut self.res, self.target, cur_tid, new_tid)?;

        Ok(self.convert())
    }

    /// A vfork child process has completed its operation.
    ///
    /// This indicates that a child process created by vfork has either called
    /// exec or terminated, so the address spaces of parent and child are no
    /// longer shared.
    ///
    /// Requires: [`Target::use_vforkdone_stop_reason`].
    pub fn vfork_done(
        mut self,
        tid: T::Tid,
    ) -> Result<StopReasonReporter<'sm, 't, T, C, true, true>, GdbStubError<T::Error, C::Error>>
    {
        self.inner
            .finish_vforkdone(&mut self.res, self.target, tid)?;

        Ok(self.convert())
    }

    /// Report that `execve` was called, where `path` is the absolute pathname
    /// of the file that was executed.
    ///
    /// Requires: [`Target::use_exec_stop_reason`].
    pub fn exec(
        mut self,
        path: impl AsRef<[u8]>,
    ) -> Result<StopReasonReporter<'sm, 't, T, C, true, true>, GdbStubError<T::Error, C::Error>>
    {
        self.inner
            .finish_exec(&mut self.res, self.target, path.as_ref())?;

        Ok(self.convert())
    }
}

/// A helper struct which enables writing arbitrary text to the GDB client
/// console (either via `write_raw`, or via the `core::fmt::Write`
/// implementation + [`output!`](crate::output) macro).
pub struct GdbConsoleWriter<'gdb, 'a, T, C>
where
    T: Target,
    C: Connection,
{
    gdb: &'gdb mut GdbStubStateMachine<'a, T, C>,
    use_rle: bool,
}

impl<'gdb, 'a, T, C> GdbConsoleWriter<'gdb, 'a, T, C>
where
    T: Target,
    C: Connection,
{
    /// Write raw data to the GDB client console.
    ///
    /// Unless you have a specific reason to use this method, you will likely be
    /// better served by using the `core::fmt::Write` implementation +
    /// [`output!`](crate::output) macros instead.
    ///
    /// The GDB RSP docs recommend that console output be ASCII, but in
    /// practice, GDB seems to be fine with receiving arbitrary binary data here
    /// (e.g: it's possible to write UTF-8 data just fine, and it renders
    /// correctly in GDB's console).
    pub fn write_raw(&mut self, data: &[u8]) -> Result<(), GdbStubError<T::Error, C::Error>> {
        let mut res = ResponseWriter::new(self.gdb.borrow_conn(), self.use_rle);
        res.write_str("O");
        res.write_hex_buf(data);
        res.flush().map_err(InternalError::from)?;
        Ok(())
    }
}

impl<'gdb, 'a, T, C> core::fmt::Write for GdbConsoleWriter<'gdb, 'a, T, C>
where
    T: Target,
    C: Connection,
{
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.write_raw(s.as_bytes())
            .map_err(|_| core::fmt::Error {})
    }
}

/// Methods which can only be called from the
/// [`GdbStubState::Running`] state.
impl<'sm, 'a, T, C> state::Running<'sm, 'a, T, C>
where
    T: Target,
    C: Connection,
{
    /// Report a target stop reason back to GDB.
    pub fn report_stop<'t>(
        self,
        target: &'t mut T,
    ) -> StopReasonReporter<'sm, 't, T, C, false, false> {
        StopReasonReporter {
            res: ResponseWriter::new(&mut self.i.conn, target.use_rle()),
            target,
            inner: &mut self.i.inner,
            state: &mut self.i.state,
        }
    }

    /// Return a struct that can be used to write arbitrary text to the GDB
    /// client console.
    ///
    /// Because this method only borrows `&mut self`, you can continue using the
    /// handle afterwards - either reporting a stop via [`report_stop`], or
    /// calling [`no_transition`](Self::no_transition) to stay in the `Running` state.
    ///
    /// [`report_stop`]: Self::report_stop
    pub fn console_writer(&mut self, target: &mut T) -> GdbConsoleWriter<'_, 'a, T, C> {
        GdbConsoleWriter {
            gdb: self.i,
            use_rle: target.use_rle(),
        }
    }

    /// Pass a byte to the GDB stub.
    pub fn incoming_data(
        self,
        target: &mut T,
        byte: u8,
    ) -> Result<StateToken, GdbStubError<T::Error, C::Error>> {
        self.i.incoming_data(target, byte)
    }
}

/// Methods which can only be called from the
/// [`GdbStubState::CtrlCInterrupt`] state.
impl<'a, T, C> state::CtrlCInterrupt<'_, 'a, T, C>
where
    T: Target,
    C: Connection,
{
    /// Acknowledge the Ctrl-C interrupt.
    ///
    /// Stubs are not required to recognize this interrupt mechanism, and the
    /// precise meaning associated with receipt of the interrupt is
    /// implementation defined. It is perfectly valid to invoke
    /// `interrupt_handled` without actually doing anything (though, given the
    /// utility of supporting Ctrl-C interrupts - this is not advised).
    ///
    /// If you wish to support Ctrl-C interrupts, prior to calling
    /// `interrupt_handled`, you should arrange for `target` to be stopped
    /// (at it's earliest convenience).
    ///
    /// The specifics of "arranging for the `target` to be stopped" will vary
    /// between target implementations.
    ///
    /// Some notes on handling Ctrl-C interrupts:
    ///
    /// - If the target supports debugging of multiple threads and/or processes,
    ///   it should attempt to interrupt _all_ currently-executing threads and
    ///   processes.
    /// - Targets that run "inline" with the `GdbStubStateMachine` (and are
    ///   therefore "implicitly paused" when this event occurs) can set a simple
    ///   boolean flag that a ctrl-c interrupt has occurred, and upon
    ///   looping-around into the `Running` state - use that flag to skip
    ///   resuming the target (and of course - retuning an appropriate stop
    ///   reason).
    /// - If you're unsure which stop reason to report in response to a ctrl-c
    ///   interrupt, reporting a [`Signal::SIGINT`] may be a sensible default.
    pub fn interrupt_handled(self) -> StateToken {
        self.i.state.transition(if self.from_idle {
            CurrentState::Idle
        } else {
            CurrentState::Running
        });
        StateToken(())
    }
}

/// Methods which can only be called from the
/// [`GdbStubState::Disconnected`] state.
impl<'a, T, C> state::Disconnected<'_, 'a, T, C>
where
    T: Target,
    C: Connection,
{
    /// Inspect why the GDB client disconnected.
    pub fn get_reason(&self) -> DisconnectReason {
        self.reason
    }

    /// Reuse the existing state machine instance, reentering the idle loop.
    pub fn return_to_idle(self) -> StateToken {
        self.i.state.transition(CurrentState::Idle);
        StateToken(())
    }
}

/// Internal helper to avoid repeating dummy `Target` boilerplate across
/// doctests.
// DEVNOTE: `#[cfg(doctest)]` cannot be used to expose helper modules from the
// library crate to doctests (Cargo compiles `libgdbstub` without `--cfg
// doctest` before running `rustdoc --test`). A `#[doc(hidden)] #[macro_export]`
// macro adds zero compiled code to `gdbstub` while letting each doctest define
// a local `MyTarget` with its own fields and inherent methods.
#[doc(hidden)]
#[macro_export]
macro_rules! __doctest_target {
    (struct $name:ident;) => {
        struct $name;
        $crate::__doctest_target!(@impl $name);
    };
    (struct $name:ident { $($field:ident : $ty:ty),* $(,)? }) => {
        struct $name { $($field: $ty),* }
        $crate::__doctest_target!(@impl $name);
    };
    (@impl $name:ident) => {
        mod __doctest_arch {
            #[derive(Default, Debug, Clone, PartialEq)]
            pub struct Regs;
            impl $crate::arch::Registers for Regs {
                type ProgramCounter = u32;
                fn pc(&self) -> u32 {
                    0
                }
                fn gdb_serialize(&self, _: impl FnMut(Option<u8>)) {}
                fn gdb_deserialize(&mut self, _: &[u8]) -> Result<(), ()> {
                    Ok(())
                }
            }

            pub enum Arch {}
            impl $crate::arch::Arch for Arch {
                type Usize = u32;
                type Registers = Regs;
                type BreakpointKind = usize;
                type RegId = ();
            }
        }

        impl $crate::target::Target for $name {
            type Error = &'static str;
            type Arch = __doctest_arch::Arch;
            type Tid = ();

            fn base_ops(
                &mut self,
            ) -> $crate::target::ext::base::BaseOps<'_, Self::Arch, Self::Error, Self::Tid> {
                $crate::target::ext::base::BaseOps::SingleThread(self)
            }

            fn support_breakpoints(
                &mut self,
            ) -> Option<$crate::target::ext::breakpoints::BreakpointsOps<'_, Self>> {
                Some(self)
            }
        }

        impl $crate::target::ext::base::singlethread::SingleThreadBase for $name {
            fn read_registers(
                &mut self,
                _: &mut __doctest_arch::Regs,
            ) -> $crate::target::TargetResult<(), Self> {
                Ok(())
            }
            fn write_registers(
                &mut self,
                _: &__doctest_arch::Regs,
            ) -> $crate::target::TargetResult<(), Self> {
                Ok(())
            }
            fn read_addrs(
                &mut self,
                _: u32,
                _: &mut [u8],
            ) -> $crate::target::TargetResult<usize, Self> {
                Ok(0)
            }
            fn write_addrs(&mut self, _: u32, _: &[u8]) -> $crate::target::TargetResult<(), Self> {
                Ok(())
            }
        }

        impl $crate::target::ext::breakpoints::Breakpoints for $name {
            fn support_sw_breakpoint(
                &mut self,
            ) -> Option<$crate::target::ext::breakpoints::SwBreakpointOps<'_, Self>> {
                Some(self)
            }
        }

        impl $crate::target::ext::breakpoints::SwBreakpoint for $name {
            fn add_sw_breakpoint(
                &mut self,
                _: u32,
                _: usize,
            ) -> $crate::target::TargetResult<bool, Self> {
                Ok(true)
            }
            fn remove_sw_breakpoint(
                &mut self,
                _: u32,
                _: usize,
            ) -> $crate::target::TargetResult<bool, Self> {
                Ok(true)
            }
        }
    };
}
