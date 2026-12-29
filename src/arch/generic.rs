//! Runtime-defined [`Arch`] implementation.

use super::Arch;
use super::Feature;
use super::RegisterTable;
use super::Regs;
use super::Role;
use super::Type;
use alloc::string::String;
use alloc::vec::Vec;

/// An [`Arch`] whose registers are only known at runtime.
///
/// **You probably don't want to use this!** Registers here are just raw
/// register numbers and byte slices, so it's up to your target to get their
/// layout, size, and byte order right. If you know your architecture at compile
/// time, there are much nicer options - see
/// [Picking an `Arch`](super#picking-an-arch).
///
/// # When to use `GenericArch`
///
/// This is a fairly niche escape hatch, but it's here if you're building
/// something that genuinely can't know its target's registers ahead of time!
/// A few real-world `gdbstub` users in this boat:
///
/// - [`probe-rs`](https://probe.rs/) - an embedded debugging toolkit that
///   discovers the connected chip's architecture and core registers dynamically
///   at probe time
/// - [`udbserver`](https://github.com/bet4it/udbserver) - a multi-architecture
///   GDB server plug-in for the Unicorn Engine
/// - [`icicle-emu`](https://github.com/icicle-emu/icicle-emu) - a
///   multi-architecture emulation framework that loads CPU descriptions at
///   runtime
///
/// # Example
///
/// Here's what using `GenericArch` looks like for an emulator that loads CPU
/// descriptions from a file:
///
/// ```
/// use gdbstub::arch::{GenericArch, GenericRegister, validate};
///
/// struct Cpu {
///     /// Sorted by register number.
///     regs: Vec<CpuRegister>,
/// }
///
/// struct CpuRegister {
///     num: u16,
///     name: String,
///     /// Value in target byte order.
///     value: Vec<u8>,
/// }
///
/// impl Cpu {
///     /// Store this on your target and return a reference from `Target::arch`.
///     fn arch(&self) -> Result<GenericArch, String> {
///         let regs = self.regs.iter().map(|reg| {
///             GenericRegister::new(reg.num, &*reg.name, reg.value.len() as u16 * 8)
///         });
///         let arch = GenericArch::new(Some("my-arch")).with_feature("my-arch.core", regs);
///         // validate in case the input file has mistakes
///         validate(&arch)?;
///         Ok(arch)
///     }
///
///     /// Called with the buffer passed to `read_registers`.
///     fn read_registers(&self, mut buf: &mut [u8]) {
///         for reg in &self.regs {
///             let (value, rest) = buf.split_at_mut(reg.value.len());
///             value.copy_from_slice(&reg.value);
///             buf = rest;
///         }
///     }
/// }
/// # let reg = |num, name: &str, value: &[u8]| {
/// #     CpuRegister { num, name: name.into(), value: value.into() }
/// # };
/// # let cpu = Cpu { regs: vec![reg(0, "a", &[1]), reg(1, "pc", &[2, 3])] };
/// # let mut buf = [0; 3];
/// # assert_eq!(gdbstub::arch::Arch::view_size(&cpu.arch().unwrap()), buf.len());
/// # cpu.read_registers(&mut buf);
/// # assert_eq!(buf, [1, 2, 3]);
/// ```
///
/// - [`Arch::Registers`] is `&mut [u8]`, holding all non-on-demand registers in
///   ascending register-number order (regardless of the order they were added),
///   with no padding.
/// - [`Arch::Register`] is `(u16, &mut [u8])` - the register number and raw
///   value bytes.
/// - [`Arch::Usize`] is `u64`, even on targets with narrower pointers.
/// - [`Arch::BreakpointKind`] is `usize`.
#[derive(Debug, Clone, Default)]
pub struct GenericArch {
    name: Option<String>,
    features: Vec<GenericFeature>,
}

#[derive(Debug, Clone)]
struct GenericFeature {
    name: String,
    on_demand: bool,
    regs: Vec<GenericRegister>,
}

impl GenericArch {
    /// Start an empty architecture that doesn't have any registers yet.
    ///
    /// See [`Arch::architecture`] for what to use as the name.
    pub fn new(name: Option<&str>) -> Self {
        GenericArch {
            name: name.map(Into::into),
            features: Vec::new(),
        }
    }

    /// Add a [`Feature`] and its registers.
    pub fn with_feature(
        self,
        name: impl Into<String>,
        regs: impl IntoIterator<Item = GenericRegister>,
    ) -> Self {
        self.add_feature(name.into(), regs.into_iter().collect(), false)
    }

    /// Add a [`Feature`] containing [on-demand registers].
    ///
    /// [on-demand registers]: RegisterTable#on-demand-registers
    pub fn with_on_demand_feature(
        self,
        name: impl Into<String>,
        regs: impl IntoIterator<Item = GenericRegister>,
    ) -> Self {
        self.add_feature(name.into(), regs.into_iter().collect(), true)
    }

    fn add_feature(mut self, name: String, regs: Vec<GenericRegister>, on_demand: bool) -> Self {
        self.features.push(GenericFeature {
            name,
            on_demand,
            regs,
        });
        self
    }
}

impl Arch for GenericArch {
    type Usize = u64;
    type Registers<'a> = &'a mut [u8];
    type Register<'a> = (u16, &'a mut [u8]);
    type BreakpointKind = usize;

    fn architecture(&self) -> Option<&str> {
        self.name.as_deref()
    }

    fn describe_registers(&self, table: &mut RegisterTable<'_>) {
        for feature in &self.features {
            let name = &feature.name;
            match feature.on_demand {
                false => table.feature(&Feature { name, regs: &[] }),
                true => table.on_demand_feature(&Feature { name, regs: &[] }),
            }
            for reg in &feature.regs {
                table.regs(&reg.as_regs());
            }
        }
    }

    fn view_registers<'a>(&self, buf: &'a mut [u8]) -> Option<&'a mut [u8]> {
        (buf.len() == self.view_size()).then_some(buf)
    }

    fn view_register<'a>(&self, num: u16, buf: &'a mut [u8]) -> Option<(u16, &'a mut [u8])> {
        (self.register_size(num) == Some(buf.len())).then_some((num, buf))
    }
}

/// A single register definition for [`GenericArch`].
///
/// An owned, single-register version of [`Regs`].
#[derive(Debug, Clone)]
pub struct GenericRegister {
    num: u16,
    name: String,
    bits: u16,
    ty: Option<Type<'static>>,
    group: String,
    save_restore: bool,
    role: Option<Role>,
}

impl GenericRegister {
    /// Create a register with number `num` and width `bits`.
    ///
    /// `name` must not be empty or contain spaces.
    pub fn new(num: u16, name: impl Into<String>, bits: u16) -> Self {
        GenericRegister {
            num,
            name: name.into(),
            bits,
            ty: None,
            group: String::new(),
            save_restore: true,
            role: None,
        }
    }

    /// See [`Regs::with_type`].
    pub fn with_type(self, ty: Type<'static>) -> Self {
        GenericRegister {
            ty: Some(ty),
            ..self
        }
    }

    /// See [`Regs::with_group`].
    pub fn with_group(self, group: impl Into<String>) -> Self {
        GenericRegister {
            group: group.into(),
            ..self
        }
    }

    /// See [`Regs::with_save_restore`].
    pub fn with_save_restore(self, save_restore: bool) -> Self {
        GenericRegister {
            save_restore,
            ..self
        }
    }

    /// See [`Regs::with_role`].
    pub fn with_role(self, role: Role) -> Self {
        GenericRegister {
            role: Some(role),
            ..self
        }
    }

    fn as_regs(&self) -> Regs<'_> {
        let mut regs = Regs::new(self.num, &self.name, self.bits)
            .with_group(&self.group)
            .with_save_restore(self.save_restore);
        if let Some(ty) = &self.ty {
            regs = regs.with_type(ty);
        }
        if let Some(role) = self.role {
            regs = regs.with_role(role);
        }
        regs
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arch::for_each_register;
    use crate::arch::table::write_xml;
    use crate::arch::validate;
    use crate::common::xml::tests::read;
    use alloc::vec;

    fn arch() -> GenericArch {
        let core = [
            GenericRegister::new(1, "pc", 32)
                .with_type(Type::CODE_PTR)
                .with_role(Role::PC),
            GenericRegister::new(0, "a", 8).with_group("general"),
        ];
        // the length of a vector might not be known in advance either
        let bytes = |count| Type::vector("bytes", &Type::U8, count);
        let vector = (0..2).map(|i| {
            GenericRegister::new(10 + i, alloc::format!("v{i}"), 256)
                .with_type(bytes(32))
                .with_save_restore(i == 0)
        });
        GenericArch::new(Some("test"))
            .with_feature("core", core)
            .with_on_demand_feature("vector", vector)
    }

    #[test]
    fn describe() {
        assert_eq!(validate(&arch()), Ok(()));
        let xml = read(4096, |xml| {
            write_xml(&arch(), false, xml.without_cache());
        });
        assert_eq!(
            xml,
            concat!(
                r#"<target version="1.0"><architecture>test</architecture>"#,
                r#"<feature name="core">"#,
                r#"<reg name="pc" bitsize="0x20" regnum="0x1" type="code_ptr" generic="pc"/>"#,
                r#"<reg name="a" bitsize="0x8" regnum="0x0" group="general"/>"#,
                r#"</feature><feature name="vector">"#,
                r#"<vector id="bytes" type="uint8" count="0x20"/>"#,
                r#"<reg name="v0" bitsize="0x100" regnum="0xa" type="bytes" "#,
                r#"encoding="vector" format="vector-uint8"/>"#,
                r#"<vector id="bytes" type="uint8" count="0x20"/>"#,
                r#"<reg name="v1" bitsize="0x100" regnum="0xb" type="bytes" "#,
                r#"encoding="vector" format="vector-uint8" save-restore="no"/>"#,
                r#"</feature></target>"#,
            )
        );

        let mut on_demand = vec![];
        for_each_register(&arch(), |reg| {
            if reg.on_demand {
                on_demand.push(reg.num);
            }
        });
        assert_eq!(on_demand, [10, 11]);
    }

    #[test]
    fn view() {
        let (arch, mut buf) = (arch(), [0; 32]);
        assert_eq!(arch.view_size(), 5);
        assert!(arch.view_registers(&mut buf[..5]).is_some());
        assert!(arch.view_registers(&mut buf[..4]).is_none());

        assert!(arch.view_register(0, &mut buf[..1]).is_some());
        assert!(arch.view_register(1, &mut buf[..1]).is_none());
        assert!(arch.view_register(2, &mut buf[..1]).is_none());
        assert!(arch.view_register(10, &mut buf).is_some());
    }

    #[test]
    fn mistakes() {
        #[track_caller]
        fn check(regs: &[(u16, &str, u16)], expected: &str) {
            let regs =
                (regs.iter()).map(|(num, name, bits)| GenericRegister::new(*num, *name, *bits));
            let e = validate(&GenericArch::new(None).with_feature("f", regs)).unwrap_err();
            assert!(e.contains(expected), "{e}");
        }
        check(&[(0, "a", 8), (0, "b", 8)], "are both number 0");
        check(&[(0, "a", 8), (1, "a", 8)], "more than one `a`");
        check(&[(0, "a", 256)], "needs a type");
        check(&[(0, "a", 0)], "size of zero");
    }
}
