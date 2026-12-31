//! The core [`Target`] trait, and all its various protocol extension traits.
//!
//! The [`Target`] trait describes how to control and modify a system's
//! execution state during a GDB debugging session, and serves as the
//! primary bridge between `gdbstub`'s generic protocol implementation and a
//! target's project/platform-specific code.
//!
//! **`Target` is the most important trait in `gdbstub`, and must be implemented
//! by all consumers of the library!**
//!
//! # Implementing `Target`
//!
//! `gdbstub` uses a technique called ["Inlineable Dyn Extension Traits"](ext)
//! (IDETs) to expose an ergonomic and extensible interface to the GDB protocol.
//! It's not a very common pattern, and can seem a little "weird" at first
//! glance, but IDETs are actually very straightforward to use!
//!
//! **TL;DR:** Whenever you see a method that returns something that looks like
//! `Option<ProtocolExtOps>`, you can enable that protocol extension by
//! implementing the `ProtocolExt` type on your target, and overriding the
//! `Option<ProtocolExtOps>` method to return `Some(self)`.
//!
//! Please refer to the [documentation in the `ext` module](ext) for more
//! information on IDETs, including a more in-depth explanation of how they
//! work, and how `Target` leverages them to provide fine grained control over
//! enabled protocol features.
//!
//! ## Associated Types
//!
//! - The [`Target::Arch`](trait.Target.html#associatedtype.Arch) associated
//!   type encodes information about the target's architecture, such as its
//!   pointer size, register layout, etc... See [Picking an
//!   `Arch`](crate::arch#picking-an-arch) for how to choose one (spoiler: you
//!   probably won't have to write it yourself).
//!
//! - The [`Target::Error`](trait.Target.html#associatedtype.Error) associated
//!   type allows implementors to plumb-through their own project-specific fatal
//!   error type into the `Target` trait. This is a big-boost to library
//!   ergonomics, as it enables consumers of `gdbstub` to preserve
//!   target-specific context while using `gdbstub`, without having to do any
//!   "error-stashing".
//!
//! For example: consider an emulated target where certain devices might return
//! a `MyEmuError::ContractViolation` error whenever they're accessed
//! "improperly" (e.g: setting registers in the wrong order). By setting `type
//! Error = MyEmuError`, the method signature of the `Target`'s `resume` method
//! becomes `fn resume(&mut self, ...) -> Result<_, MyEmuError>`, which makes it
//! possible to preserve the target-specific error while using `gdbstub`!
//!
//! ## Required Methods (Base Protocol)
//!
//! A minimal `Target` implementation only needs to implement two methods:
//!
//! - [`Target::arch`](trait.Target.html#tymethod.arch) returns the target's
//!   `Arch` value (including any enabled extensions).
//! - [`Target::base_ops`](trait.Target.html#tymethod.base_ops) is used to
//!   select which set of [`base`](crate::target::ext::base) debugging
//!   operations will be used to control the target. These are fundamental
//!   operations such as reading/writing registers and memory, etc...
//!
//! All other methods are entirely optional! Check out the
//! [`ext`](ext#modules) module for a full list of currently supported protocol
//! extensions.
//!
//! ## Optional Protocol Extensions
//!
//! The GDB protocol is _massive_, and there are plenty of optional protocol
//! extensions that targets can implement to enhance the base debugging
//! experience.
//!
//! These protocol extensions range from relatively mundane things such as
//! setting/removing breakpoints or reading/writing individual registers, but
//! also include fancy things such as support for time travel debugging, running
//! shell commands remotely, or even performing file IO on the target!
//!
//! `gdbstub` uses a somewhat unique approach to exposing these many features,
//! called **Inlinable Dyn Extension Traits (IDETs)**. While this might sound a
//! bit daunting, the API is actually quite straightforward, and described in
//! great detail under the [`ext` module's documentation](ext).
//!
//! After getting the base protocol up and running, do take a moment to skim
//! through and familiarize yourself with the [many different protocol
//! extensions](ext# modules) that `gdbstub` implements. There are some really
//! nifty ones that you might not even realize you need!
//!
//! As a suggestion on where to start, consider implementing some of the
//! breakpoint related extensions under
//! [`breakpoints`](crate::target::ext::breakpoints). While setting/removing
//! breakpoints is technically an "optional" part of the GDB protocol, I'm sure
//! you'd be hard pressed to find a debugger that doesn't support breakpoints.
//!
//! ### Note: Missing Protocol Extensions
//!
//! `gdbstub`'s development is guided by the needs of its contributors, with
//! new features being added on an "as-needed" basis.
//!
//! If there's a GDB protocol extensions you're interested in that hasn't been
//! implemented in `gdbstub` yet, (e.g: remote filesystem access, tracepoint
//! support, etc...), consider opening an issue / filing a PR on the
//! [`gdbstub` GitHub repo](https://github.com/daniel5151/gdbstub/).
//!
//! Check out the [GDB Remote Configuration Docs](https://sourceware.org/gdb/onlinedocs/gdb/Remote-Configuration.html)
//! for a table of GDB commands + their corresponding Remote Serial Protocol
//! packets.
//!
//! ### Example: A fairly minimal Single Threaded `Target`
//!
//! This example includes a handful of required and optional target features,
//! and shows off the basics of how to work with IDETs.
//!
//! ```rust
//! use gdbstub::common::Signal;
//! use gdbstub::target::{Target, TargetResult};
//! use gdbstub::target::ext::base::BaseOps;
//! use gdbstub::target::ext::base::singlethread::{
//!     SingleThreadResumeOps, SingleThreadSingleStepOps
//! };
//! use gdbstub::target::ext::base::singlethread::{
//!     SingleThreadBase, SingleThreadResume, SingleThreadSingleStep
//! };
//! use gdbstub::target::ext::breakpoints::{Breakpoints, SwBreakpoint};
//! use gdbstub::target::ext::breakpoints::{BreakpointsOps, SwBreakpointOps};
//!
//! use gdbstub_arch::arm::{ArmRegisters, Armv4t}; // as an example
//!
//! struct MyTarget {
//!     regs: [u32; 13],
//!     pc: u32,
//! }
//!
//! impl Target for MyTarget {
//!     type Error = ();
//!     type Arch = Armv4t;
//!     type Tid = ();
//!
//!     #[inline(always)]
//!     fn arch(&self) -> &Armv4t {
//!         &Armv4t
//!     }
//!
//!     #[inline(always)]
//!     fn base_ops(&mut self) -> BaseOps<Self::Arch, Self::Error, Self::Tid> {
//!         BaseOps::SingleThread(self)
//!     }
//!
//!     // opt-in to support for setting/removing breakpoints
//!     #[inline(always)]
//!     fn support_breakpoints(&mut self) -> Option<BreakpointsOps<Self>> {
//!         Some(self)
//!     }
//! }
//!
//! impl SingleThreadBase for MyTarget {
//!     fn read_registers(
//!         &mut self,
//!         regs: ArmRegisters<'_>,
//!     ) -> TargetResult<(), Self> {
//!         for (reg, val) in regs.core.r.iter_mut().zip(self.regs) {
//!             reg.set(val);
//!         }
//!         regs.core.pc.set(self.pc);
//!         // ...and so on
//!         Ok(())
//!     }
//!
//!     fn write_registers(
//!         &mut self,
//!         regs: ArmRegisters<'_>,
//!     ) -> TargetResult<(), Self> {
//!         for (reg, val) in regs.core.r.iter().zip(&mut self.regs) {
//!             *val = reg.get();
//!         }
//!         self.pc = regs.core.pc.get();
//!         // ...and so on
//!         Ok(())
//!     }
//!
//!     fn read_addrs(
//!         &mut self,
//!         start_addr: u32,
//!         data: &mut [u8],
//!     ) -> TargetResult<usize, Self> { todo!() }
//!
//!     fn write_addrs(
//!         &mut self,
//!         start_addr: u32,
//!         data: &[u8],
//!     ) -> TargetResult<(), Self> { todo!() }
//!
//!     // most targets will want to support at resumption as well...
//!
//!     #[inline(always)]
//!     fn support_resume(&mut self) -> Option<SingleThreadResumeOps<Self>> {
//!         Some(self)
//!     }
//! }
//!
//! impl SingleThreadResume for MyTarget {
//!     fn resume(
//!         &mut self,
//!         signal: Option<Signal>,
//!     ) -> Result<(), Self::Error> { todo!() }
//!
//!     // ...and if the target supports resumption, it'll likely want to support
//!     // single-step resume as well
//!
//!     #[inline(always)]
//!     fn support_single_step(
//!         &mut self
//!     ) -> Option<SingleThreadSingleStepOps<'_, Self>> {
//!         Some(self)
//!     }
//! }
//!
//! impl SingleThreadSingleStep for MyTarget {
//!     fn step(
//!         &mut self,
//!         signal: Option<Signal>,
//!     ) -> Result<(), Self::Error> { todo!() }
//! }
//!
//! impl Breakpoints for MyTarget {
//!     // there are several kinds of breakpoints - this target uses software breakpoints
//!     #[inline(always)]
//!     fn support_sw_breakpoint(&mut self) -> Option<SwBreakpointOps<Self>> {
//!         Some(self)
//!     }
//! }
//!
//! impl SwBreakpoint for MyTarget {
//!     fn add_sw_breakpoint(
//!         &mut self,
//!         addr: u32,
//!         kind: gdbstub_arch::arm::ArmBreakpointKind,
//!     ) -> TargetResult<bool, Self> { todo!() }
//!
//!     fn remove_sw_breakpoint(
//!         &mut self,
//!         addr: u32,
//!         kind: gdbstub_arch::arm::ArmBreakpointKind,
//!     ) -> TargetResult<bool, Self> { todo!() }
//! }
//! ```
//!
//! ## A note on error handling
//!
//! As you explore the various protocol extension traits, you'll often find that
//! functions don't return a typical [`Result<T, Self::Error>`],
//! and will instead return a [`TargetResult<T, Self>`].
//!
//! At first glance this might look a bit strange, since it looks like the `Err`
//! variant of `TargetResult` is `Self` instead of `Self::Error`!
//!
//! Thankfully, there's a good reason for why that's the case. In a nutshell,
//! `TargetResult` wraps a typical `Result<T, Self::Error>` with a few
//! additional error types which can be reported back to the GDB client via the
//! GDB RSP.
//!
//! For example, if the GDB client tried to read memory from invalid memory,
//! instead of immediately terminating the entire debugging session, it's
//! possible to simply return a `Err(TargetError::Errno(14)) // EFAULT`, which
//! will notify the GDB client that the operation has failed.
//!
//! See the [`TargetError`] docs for more details.
//!
//! ## A note on all the `<Self::Arch as Arch>::` syntax
//!
//! As you explore `Target` and its many extension traits, you'll enounter
//! many method signatures that use this pretty gnarly bit of Rust type syntax.
//!
//! If [rust-lang/rust#38078](https://github.com/rust-lang/rust/issues/38078)
//! gets fixed, then types like `<Self::Arch as Arch>::Foo` could be simplified
//! to just `Self::Arch::Foo`, but until then, the much more explicit
//! [fully qualified syntax](https://doc.rust-lang.org/book/ch19-03-advanced-traits.html#fully-qualified-syntax-for-disambiguation-calling-methods-with-the-same-name)
//! must be used instead.
//!
//! To improve the readability and maintainability of your own implementation,
//! it'd be best to swap out the fully qualified syntax with whatever concrete
//! type is being used. e.g: on a 32-bit target, instead of cluttering up a
//! method implementation with a parameter passed as `(addr: <Self::Arch as
//! Arch>::Usize)`, just write `(addr: u32)` directly.
use crate::arch::Arch;
use crate::common::IsValidTid;
use crate::common::xml::XmlCacheTooSmall;
use core::convert::Infallible;

pub mod ext;

/// The error type for various methods on `Target` and its assorted associated
/// extension traits.
///
/// # Error Handling over the GDB Remote Serial Protocol
///
/// The GDB Remote Serial Protocol has less-than-stellar support for error
/// handling, typically taking the form of a single-byte
/// [`errno`-style error codes](https://chromium.googlesource.com/chromiumos/docs/+/HEAD/constants/errnos.md).
/// Moreover, often times the GDB client will simply _ignore_ the specific error
/// code returned by the stub, and print a generic failure message instead.
///
/// As such, while it's certainly better to use appropriate error codes when
/// possible (e.g: returning a `EFAULT` (14) when reading from invalid memory),
/// it's often fine to simply return the more general `TargetError::NonFatal`
/// instead, and avoid the headache of picking a "descriptive" error code. Under
/// the good, `TargetError::NonFatal` is sent to the GDB client as a generic
/// `EREMOTEIO` (121) error.
///
/// # `From` and `Into` implementations
///
/// - `From<()>` -> `TargetError::NonFatal`
/// - `From<io::Error>` -> `TargetError::Io(io::Error)` (requires `std` feature)
///
/// When using a custom target-specific fatal error type, users are encouraged
/// to write the following impl to simplify error handling in `Target` methods:
///
/// ```rust
/// use gdbstub::target::TargetError;
///
/// /// Target-specific Fatal Error
/// enum MyTargetFatalError {
///     // ...
/// }
///
/// impl From<MyTargetFatalError> for TargetError<MyTargetFatalError> {
///     fn from(e: MyTargetFatalError) -> Self {
///         TargetError::Fatal(e)
///     }
/// }
/// ```
///
/// Unfortunately, a blanket impl such as `impl<T: Target> From<T::Error> for
/// TargetError<T::Error>` isn't possible, as it could result in impl conflicts.
/// For example, if a Target decided to use `()` as its fatal error type, then
/// there would be conflict with the existing `From<()>` impl.
#[non_exhaustive]
pub enum TargetError<E> {
    /// A non-specific, non-fatal error has occurred.
    NonFatal,
    /// Non-fatal I/O Error. Only available when the `std` feature is enabled.
    ///
    /// This is shorthand for [`TargetError::errno_with_msg`], using
    /// `e.raw_os_error().unwrap_or(121)` as the error code, and `e.to_string()`
    /// as the message. Error code `121` corresponds to `EREMOTEIO`.
    #[cfg(feature = "std")]
    Io(std::io::Error),
    /// An operation-specific non-fatal error code.
    Errno(u8),
    /// An operation-specific non-fatal error code, with a message. Only
    /// available when the `alloc` feature is enabled.
    ///
    /// Use [`TargetError::errno_with_msg`] to construct one.
    #[cfg(feature = "alloc")]
    ErrnoWithMsg(u8, alloc::borrow::Cow<'static, str>),
    /// A target-specific fatal error.
    ///
    /// **WARNING:** Returning this error will immediately terminate the GDB
    /// debugging session, and return a
    /// [`GdbStubError`](crate::stub::GdbStubError)!
    Fatal(E),
}

#[cfg(feature = "alloc")]
impl<E> TargetError<E> {
    /// A non-fatal error with a human-readable message. Only available when the
    /// `alloc` feature is enabled.
    ///
    /// ```rust
    /// # use gdbstub::target::TargetError;
    /// # fn example(addr: u32) -> [TargetError<()>; 2] {
    /// # [
    /// TargetError::errno_with_msg(14, "the MMU is disabled")
    /// # ,
    /// TargetError::errno_with_msg(14, format!("{addr:#x} is not mapped"))
    /// # ]
    /// # }
    /// ```
    ///
    /// Always pick a sensible error code as well. Clients that don't support
    /// messages only get to see the code, and even the ones that do won't print
    /// the message for every kind of error (e.g: GDB always reports failed
    /// memory accesses as "Cannot access memory at address ...").
    ///
    /// GDB has no way of representing `#`, `$`, and `*` in a message. They're
    /// replaced with a `?`.
    pub fn errno_with_msg(code: u8, msg: impl Into<alloc::borrow::Cow<'static, str>>) -> Self {
        TargetError::ErrnoWithMsg(code, msg.into())
    }
}

/// Converts a `()` into a `TargetError::NonFatal`.
impl<E> From<()> for TargetError<E> {
    fn from(_: ()) -> TargetError<E> {
        TargetError::NonFatal
    }
}

/// Converts a `std::io::Error` into a `TargetError::Io`.
#[cfg(feature = "std")]
impl<E> From<std::io::Error> for TargetError<E> {
    fn from(e: std::io::Error) -> TargetError<E> {
        TargetError::Io(e)
    }
}

/// Infallible conversion into [`TargetError`], enabling `?` on infallible
/// operations (such as [`XmlRequest::with_cache`](crate::common::xml::XmlRequest::with_cache)
/// backed by a growable buffer like `Vec<u8>`).
impl<E> From<Infallible> for TargetError<E> {
    fn from(e: Infallible) -> TargetError<E> {
        match e {}
    }
}

/// Convert an [`XmlCacheTooSmall`] error into a fatal [`TargetError::Fatal`].
// Only targets using fixed-size `XmlCache` storage need
// `E: From<XmlCacheTooSmall>`, so don't require it on `Target::Error`.
impl<E: From<XmlCacheTooSmall>> From<XmlCacheTooSmall> for TargetError<E> {
    fn from(e: XmlCacheTooSmall) -> TargetError<E> {
        TargetError::Fatal(e.into())
    }
}

/// A specialized `Result` type for `Target` operations. Supports reporting
/// non-fatal errors back to the GDB client.
///
/// See [`TargetError`] for more details.
///
/// _Note:_ While it's typically parameterized as `TargetResult<T, Self>`, the
/// error value is in-fact `TargetError<Self::Error>` (not `Self`).
pub type TargetResult<T, Tgt> = Result<T, TargetError<<Tgt as Target>::Error>>;

/// Controls how much architecture metadata is sent to the client in
/// `target.xml`. See [`Target::use_target_description_xml`].
///
/// `gdbstub` generates the XML automatically from [`Target::arch`]. For details
/// on the format itself, see the
/// [GDB docs](https://sourceware.org/gdb/current/onlinedocs/gdb/Target-Description-Format.html).
///
/// # Leaving out registers
///
/// Listing registers in `target.xml` takes up binary space for their names and
/// types. If you omit them, the client falls back to built-in assumptions about
/// which registers exist, their widths, and their wire order.
///
/// **[`Target::arch`] must match those assumptions**, or registers will read
/// back garbage or fail to access altogether.
///
/// There's no universal rule for what a client assumes: it varies per
/// architecture, may include legacy registers few CPUs actually have, and can
/// depend on the binary being debugged. To inspect GDB's assumptions, connect
/// to your target and run `maint print remote-registers`. If you're using an
/// [`Arch`] from `gdbstub_arch`, check its docs for notes on this.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetDescriptionXml {
    /// Send the architecture name and all register definitions.
    Full,
    /// Send only the [architecture name](Arch::architecture).
    ///
    /// GDB can [work with this](#leaving-out-registers), whereas **LLDB
    /// generally cannot** and ends up with no registers (versions prior to 19
    /// may even crash).
    ///
    /// [`Target::use_lldb_register_info`] has no effect in this mode: using
    /// both wouldn't save space and triggers a crash in LLDB 18.
    ArchOnly,
    /// Don't send a target description XML at all.
    ///
    /// Besides [assuming the register layout](#leaving-out-registers), the
    /// client must determine the architecture another way (e.g: from the
    /// executable being debugged, or via `set architecture`).
    Disabled,
}

/// Whether errors might come with a message.
#[inline(always)]
pub(crate) fn has_error_messages(target: &mut impl Target) -> bool {
    target.use_error_messages()
        && (cfg!(feature = "alloc") || target.support_error_messages().is_some())
}

/// Whether to respond to `qRegisterInfo`.
// DEVNOTE: LLDB 18 finalizes its register list after reading target XML even if
// the XML defined no registers, so responding to `qRegisterInfo` afterward
// trips an assertion. (Fixed in LLDB 19.)
#[inline(always)]
pub(crate) fn has_lldb_register_info(target: &(impl Target + ?Sized)) -> bool {
    target.use_lldb_register_info()
        && target.use_target_description_xml() != TargetDescriptionXml::ArchOnly
}

/// Describes the architecture and capabilities of a target which can be
/// debugged by [`GdbStub`](crate::stub::GdbStub).
///
/// The [`Target`] trait describes how to control and modify
/// a system's execution state during a GDB debugging session, and serves as the
/// primary bridge between `gdbstub`'s generic protocol implementation and a
/// target's project/platform-specific code.
///
/// **`Target` is the most important trait in `gdbstub`, and must be implemented
/// by anyone who uses the library!**
///
/// Please refer to the the documentation in the [`target` module](self)
/// for more information on how to implement and work with `Target` and its
/// various extension traits.
pub trait Target {
    /// The target's architecture.
    ///
    /// See [Picking an `Arch`](crate::arch#picking-an-arch) for where to get
    /// one!
    type Arch: Arch;

    /// A target-specific **fatal** error.
    type Error;

    /// The type of `thread-id` the Target supports.
    ///
    /// - For single threaded targets, this should be `()`.
    /// - For multi threaded targets, this should be [`Tid`](crate::common::Tid)
    // DEVNOTE: and in the future, multi-threaded targets will use something
    // along the lines of (Tid, Pid)
    type Tid: IsValidTid;

    /// Base operations such as reading/writing from memory/registers,
    /// stopping/resuming the target, etc....
    ///
    /// For example, on a single-threaded target:
    ///
    /// ```rust
    /// use gdbstub::target::Target;
    /// use gdbstub::target::ext::base::BaseOps;
    /// use gdbstub::target::ext::base::singlethread::SingleThreadBase;
    /// # use gdbstub::target::TargetResult;
    /// # struct MyTarget;
    ///
    /// impl Target for MyTarget {
    ///     // ...
    ///     # type Arch = gdbstub_arch::arm::Armv4t;
    ///     # type Error = ();
    ///     # type Tid = ();
    ///     # fn arch(&self) -> &Self::Arch { todo!() }
    ///
    ///     fn base_ops(&mut self) -> BaseOps<Self::Arch, Self::Error, Self::Tid> {
    ///         BaseOps::SingleThread(self)
    ///     }
    /// }
    ///
    /// // ...and then implement the associated base IDET
    /// impl SingleThreadBase for MyTarget {
    ///     // ...
    /// #   fn read_registers(
    /// #       &mut self,
    /// #       regs: gdbstub_arch::arm::ArmRegisters<'_>,
    /// #   ) -> TargetResult<(), Self> { todo!() }
    /// #
    /// #   fn write_registers(
    /// #       &mut self,
    /// #       regs: gdbstub_arch::arm::ArmRegisters<'_>,
    /// #   ) -> TargetResult<(), Self> { todo!() }
    /// #
    /// #   fn read_addrs(
    /// #       &mut self,
    /// #       start_addr: u32,
    /// #       data: &mut [u8],
    /// #   ) -> TargetResult<usize, Self> { todo!() }
    /// #
    /// #   fn write_addrs(
    /// #       &mut self,
    /// #       start_addr: u32,
    /// #       data: &[u8],
    /// #   ) -> TargetResult<(), Self> { todo!() }
    /// }
    /// ```
    fn base_ops(&mut self) -> ext::base::BaseOps<'_, Self::Arch, Self::Error, Self::Tid>;

    /// Return the target's architecture configuration (including any enabled
    /// extensions).
    ///
    /// If the configuration is static, simply return a constant reference:
    ///
    /// ```rust,ignore
    /// // using `gdbstub_arch::x86::X86_64` as an example
    /// #[inline(always)]
    /// fn arch(&self) -> &X86_64 {
    ///     &X86_64 { simd: Simd::Avx, ..X86_64::BASE }
    /// }
    /// ```
    ///
    /// Otherwise, store it on your target and return a reference to it. The
    /// configuration must remain unchanged for the duration of a debug session.
    ///
    /// _Note:_ Returning a constant produces smaller binaries, since code for
    /// unused extensions gets optimized out.
    fn arch(&self) -> &Self::Arch;

    /// If the target supports resumption, but hasn't implemented explicit
    /// support for software breakpoints (via
    /// [`SwBreakpoints`](ext::breakpoints::SwBreakpoint)), notify the user
    /// that the GDB client may set "implicit" software breakpoints by
    /// rewriting the target's instruction stream.
    ///
    /// Targets that wish to use the GDB client's implicit software breakpoint
    /// handler must explicitly **opt-in** to this somewhat surprising GDB
    /// feature by overriding this method to return `true`.
    ///
    /// # Context
    ///
    /// An "implicit" software breakpoint is set by the GDB client by manually
    /// writing a software breakpoint instruction into target memory via the
    /// target's `write_addrs` implementation. i.e: the GDB client will
    /// overwrite the target's instruction stream with a software breakpoint
    /// instruction, with the expectation that the target has a implemented a
    /// breakpoint exception handler.
    ///
    /// # Implications
    ///
    /// While this is a reasonable (and useful!) bit of behavior when targeting
    /// many classes of remote stub (e.g: bare-metal, separate process), there
    /// are many `gdbstub` implementations that do _not_ implement "software
    /// breakpoints" by naively rewriting the target's instruction stream.
    ///
    /// - e.g: a `gdbstub` implemented in an emulator is unlikely to implement
    ///   "software breakpoints" by hooking into the emulated hardware's
    ///   breakpoint handler, and would likely implement "breakpoints" by
    ///   maintaining a list of addresses to stop at as part of its core
    ///   interpreter loop.
    /// - e.g: a `gdbstub` implemented in a hypervisor would require special
    ///   coordination with the guest kernel to support software breakpoints, as
    ///   there would need to be some way to distinguish between "in-guest"
    ///   debugging, and "hypervisor" debugging.
    ///
    /// As such, `gdbstub` includes this `guard_rail_implicit_sw_breakpoints`
    /// method.
    ///
    /// As the name suggests, this method acts as a "guard rail" that
    /// warns users from accidentally opting into this "implicit" breakpoint
    /// functionality, and being exceptionally confused as to why their
    /// target is acting weird.
    ///
    /// If `gdbstub` detects that the target has not implemented a software
    /// breakpoint handler, it will check if
    /// `guard_rail_implicit_sw_breakpoints()` has been enabled, and if it
    /// has not, it will trigger a runtime error that points the user at this
    /// very documentation.
    ///
    /// # A note on breakpoints
    ///
    /// Aside from setting breakpoints at the explicit behest of the user (e.g:
    /// when setting breakpoints via the `b` command in GDB), the GDB client may
    /// also set/remove _temporary breakpoints_ as part of other commands.
    ///
    /// e.g: On targets without native support for hardware single-stepping,
    /// calling `stepi` in GDB will result in the GDB client setting a temporary
    /// breakpoint on the next instruction + resuming via `continue` instead.
    #[inline(always)]
    fn guard_rail_implicit_sw_breakpoints(&self) -> bool {
        false
    }

    /// Enable/disable support for activating "no ack mode".
    ///
    /// By default, this method returns `true`.
    ///
    /// _Author's note:_ Unless you're using `gdbstub` with a truly unreliable
    /// transport line (e.g: a noisy serial connection), it's best to support
    /// "no ack mode", as it can substantially improve debugging latency.
    ///
    /// **Warning:** `gdbstub` doesn't currently implement all necessary
    /// features for running correctly over a unreliable transport! See issue
    /// [\#137](https://github.com/daniel5151/gdbstub/issues/137) for details.
    ///
    /// # What is "No Ack Mode"?
    ///
    /// From the [GDB RSP docs](https://sourceware.org/gdb/onlinedocs/gdb/Packet-Acknowledgment.html#Packet-Acknowledgment):
    ///
    /// > By default, when either the host or the target machine receives a
    /// > packet, the first response expected is an acknowledgment: either '+'
    /// > (to indicate the package was received correctly) or '-' (to request
    /// > retransmission). This mechanism allows the GDB remote protocol to
    /// > operate over unreliable transport mechanisms, such as a serial line.
    /// >
    /// > In cases where the transport mechanism is itself reliable (such as a
    /// > pipe or TCP connection), the '+'/'-' acknowledgments are redundant. It
    /// > may be desirable to disable them in that case to reduce communication
    /// > overhead, or for other reasons. This can be accomplished by means of
    /// > the 'QStartNoAckMode' packet
    #[inline(always)]
    fn use_no_ack_mode(&self) -> bool {
        true
    }

    /// Enable/disable sending error messages to clients that support them.
    ///
    /// By default, this method returns `true`.
    ///
    /// If disabled, only the error code is sent.
    ///
    /// There are two ways to come up with a message:
    ///
    /// - `TargetError::errno_with_msg` (requires the `alloc` feature)
    /// - [`Target::support_error_messages`]
    #[inline(always)]
    fn use_error_messages(&self) -> bool {
        true
    }

    /// Enable/disable using the more efficient `X` packet to write to target
    /// memory (as opposed to the basic `M` packet).
    ///
    /// By default, this method returns `true`.
    ///
    /// _Author's note:_ Unless you're _really_ trying to squeeze `gdbstub` onto
    /// a particularly resource-constrained platform, you may as well leave this
    /// optimization enabled.
    #[inline(always)]
    fn use_x_upcase_packet(&self) -> bool {
        true
    }

    /// Enable/disable using the more efficient `x` packet to read to target
    /// memory (as opposed to the basic `m` packet).
    ///
    /// **By default, this method returns `false`.**
    ///
    /// This packet is disabled by default in order to maximize out-of-the-box
    /// compatibility between `gdbstub` and all released GDB and LLDB versions.
    /// For more context, see the discussion at
    /// [daniel5151/gdbstub#163](https://github.com/daniel5151/gdbstub/issues/163#issuecomment-4049691552).
    ///
    /// `gdbstub` implements the `x` packet according to the GDB RSP spec, and
    /// as such, enabling this packet will break compatibility with older LLDB
    /// version.
    ///
    /// _Author's note:_ If you are _certain_ that your target will only even be
    /// debugged used alongside a sufficiently recent GDB / LLDB version (i.e:
    /// those released sometime after ~early 2026), you can set this to `true`
    /// for improved performance. That said, unless you're planning to fetch
    /// a _lot_ of memory data from your `Target`, you may as well leave
    /// this optimization disabled, and guarantee client compatibility.
    #[inline(always)]
    fn use_x_lowcase_packet(&self) -> bool {
        false
    }

    /// Whether `gdbstub` should provide a "stub" `resume` implementation on
    /// targets without support for resumption.
    ///
    /// At the time of writing, the mainline GDB client does not gracefully
    /// handle targets that do not support support resumption, and will hang
    /// indefinitely if a user inadvertently attempts to `continue` or `step`
    /// such a target.
    ///
    /// To make the `gdbstub` user experience a bit better, the library includes
    /// bit of "stub" code to gracefully handle these cases.
    ///
    /// If a user attempts to resume a target that hasn't implemented support
    /// for resumption, `gdbstub` will write a brief message back to the GDB
    /// client console, and will immediately return a "stopped with TRAP" stop
    /// reason.
    ///
    /// This method controls whether or not this bt of behavior is enabled.
    ///
    /// _Author's note:_ Unless you're _really_ trying to squeeze `gdbstub` onto
    /// a particularly resource-constrained platform, you may as well leave this
    /// enabled. The resulting stub code is entirely optimized out on targets
    /// that implement support for resumption.
    #[inline(always)]
    fn use_resume_stub(&self) -> bool {
        true
    }

    /// Enable/Disable the use of run-length encoding on outgoing packets.
    ///
    /// This is enabled by default, as RLE can save substantial amounts of
    /// bandwidth down the wire.
    ///
    /// _Author's note:_ There are essentially no reasons to disable RLE, unless
    /// you happen to be using a custom GDB client that doesn't support RLE.
    #[inline(always)]
    fn use_rle(&self) -> bool {
        true
    }

    /// What to include in the target description XML.
    ///
    /// This is how the client finds out about your target's architecture and
    /// register layout. Defaults to [`TargetDescriptionXml::Full`].
    ///
    /// _Author's note:_ Having the client autodetect your target's architecture
    /// and register set is really useful, so unless you're _really_ trying to
    /// squeeze `gdbstub` onto a particularly resource-constrained platform, you
    /// may as well leave this as is. If you do change it, make sure to read
    /// about the trade-offs of [leaving out registers].
    ///
    /// [leaving out registers]: TargetDescriptionXml#leaving-out-registers
    #[inline(always)]
    fn use_target_description_xml(&self) -> TargetDescriptionXml {
        TargetDescriptionXml::Full
    }

    /// (LLDB extension) Whether to send register information via
    /// `qRegisterInfo`.
    ///
    /// LLDB uses this as a fallback when it couldn't obtain register
    /// definitions from `target.xml` (e.g: in an LLDB build without XML
    /// support).
    ///
    /// See the `qRegisterInfo` section of the
    /// [LLDB docs](https://lldb.llvm.org/resources/lldbgdbremote.html) for more
    /// details.
    ///
    /// Has no effect if [`use_target_description_xml`] returns
    /// [`TargetDescriptionXml::ArchOnly`].
    ///
    /// _Author's note:_ Having the LLDB client autodetect your target's
    /// register set is really useful, so unless you're _really_ trying to
    /// squeeze `gdbstub` onto a particularly resource-constrained platform, you
    /// may as well leave this enabled.
    ///
    /// [`use_target_description_xml`]: Self::use_target_description_xml
    #[inline(always)]
    fn use_lldb_register_info(&self) -> bool {
        true
    }

    /// Enable the use of [`StopReasonReporter::fork`].
    ///
    /// By default, this method returns `true`.
    ///
    /// _Author's note:_ Unless you're _really_ trying to squeeze `gdbstub` onto
    /// a particularly resource-constrained platform, you may as well leave this
    /// enabled.
    ///
    /// [`StopReasonReporter::fork`]: crate::stub::state_machine::StopReasonReporter::fork
    #[inline(always)]
    fn use_fork_stop_reason(&self) -> bool {
        true
    }

    /// Enable the use of [`StopReasonReporter::vfork`].
    ///
    /// By default, this method returns `true`.
    ///
    /// _Author's note:_ Unless you're _really_ trying to squeeze `gdbstub` onto
    /// a particularly resource-constrained platform, you may as well leave this
    /// enabled.
    ///
    /// [`StopReasonReporter::vfork`]: crate::stub::state_machine::StopReasonReporter::vfork
    #[inline(always)]
    fn use_vfork_stop_reason(&self) -> bool {
        true
    }

    /// Enable the use of [`StopReasonReporter::vfork_done`].
    ///
    /// By default, this method returns `true`.
    ///
    /// _Author's note:_ Unless you're _really_ trying to squeeze `gdbstub` onto
    /// a particularly resource-constrained platform, you may as well leave this
    /// enabled.
    ///
    /// [`StopReasonReporter::vfork_done`]: crate::stub::state_machine::StopReasonReporter::vfork_done
    #[inline(always)]
    fn use_vforkdone_stop_reason(&self) -> bool {
        true
    }

    /// Enable the use of [`StopReasonReporter::exec`].
    ///
    /// By default, this method returns `true`.
    ///
    /// _Author's note:_ Unless you're _really_ trying to squeeze `gdbstub` onto
    /// a particularly resource-constrained platform, you may as well leave this
    /// enabled.
    ///
    /// [`StopReasonReporter::exec`]: crate::stub::state_machine::StopReasonReporter::exec
    #[inline(always)]
    fn use_exec_stop_reason(&self) -> bool {
        true
    }

    /// Support for setting / removing breakpoints.
    #[inline(always)]
    fn support_breakpoints(&mut self) -> Option<ext::breakpoints::BreakpointsOps<'_, Self>> {
        None
    }

    /// Support for handling custom GDB `monitor` commands.
    #[inline(always)]
    fn support_monitor_cmd(&mut self) -> Option<ext::monitor_cmd::MonitorCmdOps<'_, Self>> {
        None
    }

    /// Support for Extended Mode operations.
    #[inline(always)]
    fn support_extended_mode(&mut self) -> Option<ext::extended_mode::ExtendedModeOps<'_, Self>> {
        None
    }

    /// Support for handling requests to get the target's current section (or
    /// segment) offsets.
    #[inline(always)]
    fn support_section_offsets(
        &mut self,
    ) -> Option<ext::section_offsets::SectionOffsetsOps<'_, Self>> {
        None
    }

    /// Support for setting / removing tracepoints.
    #[inline(always)]
    fn support_tracepoints(&mut self) -> Option<ext::tracepoints::TracepointsOps<'_, Self>> {
        None
    }

    /// Support for reading the target's memory map.
    #[inline(always)]
    fn support_memory_map(&mut self) -> Option<ext::memory_map::MemoryMapOps<'_, Self>> {
        None
    }

    /// Support for flash memory operations.
    #[inline(always)]
    fn support_flash_operations(&mut self) -> Option<ext::flash::FlashOps<'_, Self>> {
        None
    }

    /// Support for setting / removing syscall catchpoints.
    #[inline(always)]
    fn support_catch_syscalls(
        &mut self,
    ) -> Option<ext::catch_syscalls::CatchSyscallsOps<'_, Self>> {
        None
    }

    /// Support for Host I/O operations.
    #[inline(always)]
    fn support_host_io(&mut self) -> Option<ext::host_io::HostIoOps<'_, Self>> {
        None
    }

    /// Support for describing errors using text, without having to allocate.
    #[inline(always)]
    fn support_error_messages(
        &mut self,
    ) -> Option<ext::error_messages::ErrorMessagesOps<'_, Self>> {
        None
    }

    /// Support for reading the current exec-file.
    #[inline(always)]
    fn support_exec_file(&mut self) -> Option<ext::exec_file::ExecFileOps<'_, Self>> {
        None
    }

    /// Support for reading the target's Auxillary Vector.
    #[inline(always)]
    fn support_auxv(&mut self) -> Option<ext::auxv::AuxvOps<'_, Self>> {
        None
    }

    /// Support for reading a list of libraries for SVR4 (System-V/Unix)
    /// platforms.
    #[inline(always)]
    fn support_libraries_svr4(&mut self) -> Option<ext::libraries::LibrariesSvr4Ops<'_, Self>> {
        None
    }

    /// Support for reading a list of libraries (Windows/generic format).
    ///
    /// This is used for targets where library offsets are maintained externally
    /// (e.g., Windows PE targets).
    #[inline(always)]
    fn support_libraries(&mut self) -> Option<ext::libraries::LibrariesOps<'_, Self>> {
        None
    }

    /// (LLDB extension) Support for reporting host information.
    #[inline(always)]
    fn support_host_info(&mut self) -> Option<ext::host_info::HostInfoOps<'_, Self>> {
        None
    }

    /// (LLDB extension) Support for reporting process information.
    #[inline(always)]
    fn support_process_info(&mut self) -> Option<ext::process_info::ProcessInfoOps<'_, Self>> {
        None
    }

    /// (LLDB extension) Support for WebAssembly (Wasm)-specific commands.
    #[inline(always)]
    fn support_wasm(&mut self) -> Option<ext::wasm::WasmOps<'_, Self>> {
        None
    }
}

macro_rules! __delegate {
    (fn $op:ident(&mut $this:ident) $($sig:tt)*) => {
        fn $op(&mut $this) $($sig)* {
            (**$this).$op()
        }
    };

    (fn $op:ident(&$this:ident) $($sig:tt)*) => {
        fn $op(&$this) $($sig)* {
            (**$this).$op()
        }
    }
}

macro_rules! __delegate_support {
    ($ext:ident, $extpath:ident) => {
        pastey::paste! {
            __delegate!(fn [<support_ $ext>](&mut self) -> Option<ext::$extpath::[<$ext:camel Ops>]<'_, Self>>);
        }
    };

    ($ext:ident) => {
        __delegate_support!($ext, $ext);
    };
}

macro_rules! impl_dyn_target {
    ($type:ty) => {
        // a method that isn't delegated would silently use the default
        // implementation instead of the target's
        #[deny(clippy::missing_trait_methods)]
        impl<A, E, Tid> Target for $type
        where
            A: Arch,
            Tid: crate::common::IsValidTid,
        {
            type Arch = A;
            type Error = E;
            type Tid = Tid;

            __delegate!(fn arch(&self) -> &Self::Arch);
            __delegate!(fn base_ops(&mut self) -> ext::base::BaseOps<'_, Self::Arch, Self::Error, Self::Tid>);

            __delegate!(fn guard_rail_implicit_sw_breakpoints(&self) -> bool);

            __delegate!(fn use_error_messages(&self) -> bool);
            __delegate!(fn use_fork_stop_reason(&self) -> bool);
            __delegate!(fn use_lldb_register_info(&self) -> bool);
            __delegate!(fn use_no_ack_mode(&self) -> bool);
            __delegate!(fn use_resume_stub(&self) -> bool);
            __delegate!(fn use_rle(&self) -> bool);
            __delegate!(fn use_target_description_xml(&self) -> TargetDescriptionXml);
            __delegate!(fn use_vfork_stop_reason(&self) -> bool);
            __delegate!(fn use_vforkdone_stop_reason(&self) -> bool);
            __delegate!(fn use_exec_stop_reason(&self) -> bool);
            __delegate!(fn use_x_lowcase_packet(&self) -> bool);
            __delegate!(fn use_x_upcase_packet(&self) -> bool);

            // TODO: (breaking) fix inconsistencies in `support_` naming
            __delegate_support!(auxv);
            __delegate_support!(breakpoints);
            __delegate_support!(catch_syscalls);
            __delegate_support!(error_messages);
            __delegate_support!(exec_file);
            __delegate_support!(extended_mode);
            __delegate!(fn support_flash_operations(&mut self) -> Option<ext::flash::FlashOps<'_, Self>>);
            __delegate_support!(host_info);
            __delegate_support!(host_io);
            __delegate_support!(libraries);
            __delegate!(fn support_libraries_svr4(&mut self) -> Option<ext::libraries::LibrariesSvr4Ops<'_, Self>>);
            __delegate_support!(memory_map);
            __delegate_support!(monitor_cmd);
            __delegate_support!(process_info);
            __delegate_support!(section_offsets);
            __delegate_support!(tracepoints);
            __delegate_support!(wasm);
        }
    };
}

impl_dyn_target!(&mut dyn Target<Arch = A, Error = E, Tid = Tid>);
#[cfg(feature = "alloc")]
impl_dyn_target!(alloc::boxed::Box<dyn Target<Arch = A, Error = E, Tid = Tid>>);
