//! Register table and description types.

use super::Arch;
use super::Type;
use crate::common::xml::XmlWriter;
use crate::protocol::SplitExt;

/// One or more consecutive registers that differ only in name and number.
///
/// See [`Arch::describe_registers`] for an example.
#[derive(Debug, Clone, Copy)]
pub struct Regs<'a> {
    first: u16,
    names: &'a str,
    count: u16,
    bits: u16,
    ty: Option<&'a Type<'a>>,
    group: &'a str,
    save_restore: bool,
    role: Option<Role>,
}

/// What a register is used for (e.g: PC, SP, FP). See [`Regs::with_role`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Role(&'static str);

impl Role {
    /// Program counter.
    pub const PC: Role = Role("pc");
    /// Stack pointer.
    pub const SP: Role = Role("sp");
    /// Frame pointer.
    pub const FP: Role = Role("fp");
    /// Return address.
    pub const RA: Role = Role("ra");
    /// CPU flags.
    pub const FLAGS: Role = Role("flags");
}

/// Iterate over space separated names.
fn split_names(names: &str) -> impl Iterator<Item = &[u8]> {
    names
        .as_bytes()
        .split_on(b' ')
        .filter(|name| !name.is_empty())
}

/// Count space separated names.
const fn count_names(names: &str) -> u16 {
    let names = names.as_bytes();
    let (mut i, mut count, mut in_name) = (0, 0, false);
    while i < names.len() {
        let is_name = names[i] != b' ';
        if is_name && !in_name {
            count += 1;
        }
        in_name = is_name;
        i += 1;
    }
    count
}

impl<'a> Regs<'a> {
    /// Consecutively numbered registers starting at `first`.
    ///
    /// `names` is space-separated, and `bits` is the width of each register.
    pub const fn new(first: u16, names: &'a str, bits: u16) -> Self {
        Regs {
            first,
            names,
            count: count_names(names),
            bits,
            ty: None,
            group: "",
            save_restore: true,
            role: None,
        }
    }

    /// Set the register type.
    ///
    /// Defaults to an integer, which only works for 8-, 16-, 32-, or 64-bit
    /// registers.
    pub const fn with_type(self, ty: &'a Type<'a>) -> Self {
        Regs {
            ty: Some(ty),
            ..self
        }
    }

    /// Set the debugger register group (e.g: `general`, `float`, `vector`).
    pub const fn with_group(self, group: &'a str) -> Self {
        Regs { group, ..self }
    }

    /// Set whether debuggers preserve these registers when calling a function
    /// on the target (e.g: `print foo()`). Enabled by default.
    ///
    /// Preserving them means reading all registers before the call and writing
    /// them back afterward, including [on-demand registers]. Disable this for
    /// system-control registers where doing so is slow at best and has side
    /// effects at worst, but leave it on for registers regular code might
    /// clobber!
    ///
    /// [on-demand registers]: RegisterTable#on-demand-registers
    pub const fn with_save_restore(self, save_restore: bool) -> Self {
        Regs {
            save_restore,
            ..self
        }
    }

    /// Set what the register is used for (e.g: PC, SP, FP).
    ///
    /// Debuggers already know this for standard architectures, so it's only
    /// needed for custom or unrecognized ones.
    pub const fn with_role(self, role: Role) -> Self {
        Regs {
            role: Some(role),
            ..self
        }
    }

    /// Size of each register in bytes.
    const fn size(&self) -> usize {
        self.bits.div_ceil(8) as usize
    }

    /// Lowest register number in this group that is `>= num`.
    fn num_from(&self, num: usize) -> Option<usize> {
        let first = usize::from(self.first);
        let num = num.max(first);
        (num - first < usize::from(self.count)).then_some(num)
    }

    /// Iterate over `(number, name)` pairs.
    fn iter(&self) -> impl Iterator<Item = (usize, &'a [u8])> {
        (usize::from(self.first)..).zip(split_names(self.names))
    }
}

/// A named group of registers.
///
/// Debuggers recognize certain standard feature names and expect them to define
/// specific registers. See [the GDB standard features docs](https://sourceware.org/gdb/current/onlinedocs/gdb/Standard-Target-Features.html)
/// and [GDB's built-in feature XMLs](https://github.com/bminor/binutils-gdb/tree/master/gdb/features).
///
/// Custom feature names are fine too - debuggers can still display registers
/// from unrecognized features.
#[derive(Debug, Clone, Copy)]
pub struct Feature<'a> {
    /// Feature name (e.g: `org.gnu.gdb.arm.core`).
    pub name: &'a str,
    /// Registers belonging to this feature.
    pub regs: &'a [Regs<'a>],
}

pub(crate) enum Entry<'a> {
    Feature(&'a str),
    Regs { regs: &'a Regs<'a>, on_demand: bool },
}

/// Equivalent to `FnMut(Entry<'_>)`, but avoids putting `FnOnce::call_once` in
/// the vtable (which would emit a duplicate copy of every closure).
trait Visitor {
    fn entry(&mut self, entry: Entry<'_>);
}

impl<F: FnMut(Entry<'_>)> Visitor for F {
    fn entry(&mut self, entry: Entry<'_>) {
        self(entry)
    }
}

/// Collects all registers supported by a target. See
/// [`Arch::describe_registers`].
///
/// # On-demand registers
///
/// Registers added via [`feature`] are accessed in _bulk_: debuggers read all
/// of them whenever the target stops, and they must all fit in the
/// [packet buffer]. That isn't always desirable - some registers are slow to
/// access, have side effects on read, or simply take up too much space.
///
/// Registers added via [`on_demand_feature`] are excluded from bulk access.
/// They're not part of `read_registers` and `write_registers`, and get accessed
/// one at a time through [`SingleRegisterAccess`] instead (e.g: when running
/// `print $mcause`). As such, they don't increase the required packet buffer
/// size, making this a good option for large register sets (such as SIMD) on
/// RAM-constrained targets.
///
/// _Note:_ Debuggers don't just access them when you ask for one by name! GDB
/// also reads all of them when calling a function on the target (unless
/// disabled via [`Regs::with_save_restore`]), and usually for `info registers`
/// as well.
///
/// A few requirements to keep in mind:
///
/// - Targets must implement [`SingleRegisterAccess`].
/// - On-demand registers are not included in [`Arch::Registers`].
/// - They must have higher register numbers than all regular registers.
///
/// [packet buffer]: crate::stub::GdbStubBuilder::packet_buffer_size
/// [`feature`]: Self::feature
/// [`on_demand_feature`]: Self::on_demand_feature
/// [`SingleRegisterAccess`]: crate::target::ext::base::single_register_access::SingleRegisterAccess
// DEVNOTE: on-demand registers are excluded from `g` / `G` packets. They must
// be numbered last because debuggers infer omitted registers from the `g`
// packet's length.
pub struct RegisterTable<'a> {
    visitor: &'a mut dyn Visitor,
    on_demand: bool,
}

impl RegisterTable<'_> {
    /// Add a feature and all of its registers.
    pub fn feature(&mut self, feature: &Feature<'_>) {
        self.add_feature(feature, false)
    }

    /// Add a feature containing [on-demand registers](#on-demand-registers).
    pub fn on_demand_feature(&mut self, feature: &Feature<'_>) {
        self.add_feature(feature, true)
    }

    /// Append additional registers to the most recently added feature.
    ///
    /// Useful for registers only known at runtime, which can be pushed one by
    /// one without allocating a slice upfront.
    pub fn regs(&mut self, regs: &Regs<'_>) {
        let on_demand = self.on_demand;
        self.visitor.entry(Entry::Regs { regs, on_demand });
    }

    fn add_feature(&mut self, feature: &Feature<'_>, on_demand: bool) {
        self.on_demand = on_demand;
        self.visitor.entry(Entry::Feature(feature.name));
        for regs in feature.regs {
            self.regs(regs);
        }
    }
}

fn visit(arch: &(impl Arch + ?Sized), mut visitor: impl FnMut(Entry<'_>)) {
    arch.describe_registers(&mut RegisterTable {
        visitor: &mut visitor,
        on_demand: false,
    });
}

/// Minimal metadata `gdbstub` needs to access a register.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Slot {
    pub num: usize,
    pub size: usize,
    pub on_demand: bool,
}

/// Find the lowest-numbered register `>= num`.
pub(crate) fn find_from(arch: &(impl Arch + ?Sized), num: usize) -> Option<Slot> {
    let mut slot: Option<Slot> = None;
    visit(arch, |entry| {
        if let Entry::Regs { regs, on_demand } = entry
            && let Some(num) = regs.num_from(num)
            && slot.is_none_or(|slot| num < slot.num)
        {
            slot = Some(Slot {
                num,
                size: regs.size(),
                on_demand,
            });
        }
    });
    slot
}

/// Find the register numbered `num`.
pub(crate) fn find(arch: &(impl Arch + ?Sized), num: usize) -> Option<Slot> {
    find_from(arch, num).filter(|slot| slot.num == num)
}

/// Total byte size of all non-on-demand registers.
pub(crate) fn view_size(arch: &(impl Arch + ?Sized)) -> usize {
    let mut size = 0;
    visit(arch, |entry| {
        if let Entry::Regs {
            regs,
            on_demand: false,
        } = entry
        {
            size += regs.size() * usize::from(regs.count);
        }
    });
    size
}

/// Write the target description XML (`target.xml`). If `arch_only` is true,
/// register definitions are omitted.
///
/// Returns `true` if the description includes any on-demand registers.
#[inline(always)] // `arch_only` tends to be constant
pub(crate) fn write_xml(arch: &impl Arch, arch_only: bool, xml: &mut XmlWriter<'_>) -> bool {
    xml.raw("<target version=\"1.0\">");
    if let Some(name) = arch.architecture() {
        xml.raw("<architecture>").raw(name).raw("</architecture>");
    }
    let on_demand = !arch_only && write_features(arch, xml);
    xml.raw("</target>");
    on_demand
}

fn write_features(arch: &impl Arch, xml: &mut XmlWriter<'_>) -> bool {
    let mut end = "";
    let mut any_on_demand = false;
    visit(arch, |entry| match entry {
        Entry::Feature(name) => {
            xml.raw(end).raw("<feature name=\"").raw(name).raw("\">");
            end = "</feature>";
        }
        Entry::Regs { regs, on_demand } => {
            any_on_demand |= on_demand;
            if let Some(ty) = regs.ty {
                ty.define(xml);
            }
            for (num, name) in regs.iter() {
                xml.raw("<reg name=\"").raw_bytes(name);
                xml.raw("\" bitsize=\"").hex(regs.bits.into());
                xml.raw("\" regnum=\"").hex(num as u64);
                if let Some(ty) = regs.ty {
                    xml.raw("\" type=\"").raw(ty.name);
                }
                if regs.bits > 64 {
                    // LLDB looks up types by name and treats unknown ones as
                    // integers, which fails for registers wider than 64 bits.
                    xml.raw("\" encoding=\"vector\" format=\"vector-uint8");
                }
                if !regs.group.is_empty() {
                    xml.raw("\" group=\"").raw(regs.group);
                }
                if !regs.save_restore {
                    xml.raw("\" save-restore=\"no");
                }
                if let Some(Role(role)) = regs.role {
                    xml.raw("\" generic=\"").raw(role);
                }
                xml.raw("\"/>");
            }
        }
    });
    xml.raw(end);
    any_on_demand
}

/// Describe a single register in LLDB's `qRegisterInfo` format.
///
/// Returns `Some(on_demand)`, or `None` once past the last register.
pub(crate) fn write_lldb_info(
    arch: &impl Arch,
    num: usize,
    // using a generic closure here inflates code size significantly
    write: &mut dyn FnMut(&[u8]),
) -> Option<bool> {
    let mut found = None;
    let mut is_gap = false;
    visit(arch, |entry| {
        let Entry::Regs { regs, on_demand } = entry else {
            return;
        };
        let Some((_, name)) = regs.iter().find(|(n, _)| *n == num) else {
            is_gap |= !on_demand && regs.num_from(num).is_some();
            return;
        };
        found = Some(on_demand);
        write(b"name:");
        write(name);
        write(b";bitsize:0x");
        for shift in [12, 8, 4, 0] {
            let digit = (regs.bits >> shift) as u8 & 0xf;
            write(&[digit + if digit < 10 { b'0' } else { b'a' - 10 }]);
        }
        if regs.bits > 64 {
            write(b";encoding:vector;format:vector-uint8");
        }
        if let Some(Role(role)) = regs.role {
            write(b";generic:");
            write(role.as_bytes());
        }
        write(b";");
    });
    if found.is_none() && is_gap {
        // LLDB requires consecutive register numbers, so gaps must be filled.
        // Because sub-registers (`container-regs`) don't consume bytes in `g`,
        // this leaves the bulk packet layout untouched.
        //
        // Gaps after the last bulk register are left unfilled since on-demand
        // numbers can be very sparse (e.g: AArch64 system registers).
        write(b"name:reserved;bitsize:8;container-regs:0;");
        found = Some(false);
    }
    found
}

/// Metadata for a register described by an [`Arch`]. See [`for_each_register`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct RegisterInfo<'a> {
    /// Register number (matching [`Register::num`](super::Register::num)).
    pub num: u16,
    /// Register name.
    pub name: &'a str,
    /// Register size in bytes.
    pub size: usize,
    /// Whether this is an
    /// [on-demand register](RegisterTable#on-demand-registers).
    pub on_demand: bool,
}

/// Iterate over all of an architecture's registers in the order they were added
/// to the [`RegisterTable`].
#[allow(clippy::disallowed_methods)] // not used internally by `gdbstub`
pub fn for_each_register(arch: &impl Arch, mut f: impl FnMut(RegisterInfo<'_>)) {
    visit(arch, |entry| {
        if let Entry::Regs { regs, on_demand } = entry {
            for (num, name) in regs.iter() {
                f(RegisterInfo {
                    num: num as u16,
                    name: core::str::from_utf8(name).unwrap_or_default(),
                    size: regs.size(),
                    on_demand,
                });
            }
        }
    });
}

/// Check an [`Arch`] implementation for mistakes!
///
/// Bugs in an `Arch` impl tend to show up as registers silently displaying the
/// wrong value. It's a good idea to call this in a unit test (or once at
/// startup if your target builds its `Arch` at runtime).
#[cfg(feature = "alloc")]
pub fn validate<A: Arch>(arch: &A) -> Result<(), alloc::string::String> {
    use super::Register;
    use alloc::collections::BTreeMap;
    use alloc::collections::BTreeSet;
    use alloc::format;
    use alloc::string::String;

    let mut res = Ok(());
    let mut check = |ok: bool, msg: &dyn Fn() -> String| {
        if !ok && res.is_ok() {
            res = Err(msg());
        }
    };

    let mut has_feature = false;
    let mut names = BTreeSet::new();
    let mut nums = BTreeMap::new();
    visit(arch, |entry| match entry {
        Entry::Feature(_) => has_feature = true,
        Entry::Regs { regs, on_demand } => {
            let Regs { bits, count, .. } = *regs;
            let in_names = regs.names;
            check(has_feature, &|| {
                format!("`{in_names}` isn't part of a feature")
            });
            check(count != 0, &|| {
                format!("register {} doesn't have a name", regs.first)
            });
            check(bits != 0, &|| format!("`{in_names}` has a size of zero"));
            match regs.ty {
                // GDB may crash otherwise
                None => check(matches!(bits, 8 | 16 | 32 | 64), &|| {
                    format!("`{in_names}` needs a type, as there are no {bits}-bit integers")
                }),
                Some(ty) => {
                    let valid = ty.validate();
                    check(valid.is_ok(), &|| valid.clone().unwrap_err());
                    check(ty.bits == 0 || ty.bits == bits, &|| {
                        let (ty, ty_bits) = (ty.name, ty.bits);
                        format!("`{in_names}` is {bits} bits, but `{ty}` is {ty_bits} bits")
                    });
                }
            }
            for (num, name) in regs.iter() {
                let name = String::from_utf8_lossy(name).into_owned();
                check(!name.contains(['<', '>', '&', '"', ';', ':']), &|| {
                    format!("`{name}` isn't a valid name")
                });
                check(names.insert(name.clone()), &|| {
                    format!("there's more than one `{name}`")
                });
                let raw = u16::try_from(num).unwrap_or(u16::MAX);
                let mut buf = alloc::vec![0; regs.size()];
                match arch.view_register(raw, &mut buf) {
                    Some(reg) => {
                        let (actual, size) = (reg.num(), reg.as_bytes().len());
                        check(actual == raw, &|| {
                            format!(
                                "`{name}` is number {num}, but `view_register` returns {actual}"
                            )
                        });
                        check(size == regs.size(), &|| {
                            format!("`{name}` is {bits} bits, but `as_bytes` returns {size} bytes")
                        });
                    }
                    None => check(false, &|| {
                        format!("`{name}` is {bits} bits, which `view_register` doesn't accept")
                    }),
                }
                let size = arch.register_size(raw);
                check(size == Some(regs.size()), &|| {
                    format!("`{name}` is {bits} bits, but `register_size` returns {size:?}")
                });
                if let Some((other, _)) = nums.insert(num, (name.clone(), on_demand)) {
                    check(false, &|| {
                        format!("`{name}` and `{other}` are both number {num}")
                    });
                }
            }
        }
    });

    let mut first_on_demand = None;
    for (name, on_demand) in nums.values() {
        match first_on_demand {
            None if *on_demand => first_on_demand = Some(name),
            Some(first) => check(*on_demand, &|| {
                format!(
                    "`{name}` is numbered higher than `{first}`, which is an on-demand register"
                )
            }),
            _ => {}
        }
    }

    let size = view_size(arch);
    let actual = arch.view_size();
    check(actual == size, &|| {
        format!("registers add up to {size} bytes, but `view_size` returns {actual}")
    });
    let mut buf = alloc::vec![0; size];
    check(arch.view_registers(&mut buf).is_some(), &|| {
        format!("registers add up to {size} bytes, which `view_registers` doesn't accept")
    });
    res
}

#[cfg(all(test, feature = "alloc"))]
mod tests {
    use super::super::Bits;
    use super::*;
    use crate::common::xml::tests::read;
    use alloc::string::String;
    use alloc::vec::Vec;

    /// Regular registers, followed by on-demand ones.
    struct TestArch<'a>(&'a [Regs<'a>], &'a [Regs<'a>]);

    impl Arch for TestArch<'_> {
        type Usize = u32;
        type Registers<'a> = &'a mut [u8];
        type Register<'a> = (u16, &'a mut [u8]);
        type BreakpointKind = usize;

        fn architecture(&self) -> Option<&str> {
            Some("test")
        }

        fn describe_registers(&self, table: &mut RegisterTable<'_>) {
            table.feature(&Feature {
                name: "a",
                regs: self.0,
            });
            table.on_demand_feature(&Feature {
                name: "b",
                regs: &[],
            });
            self.1.iter().for_each(|regs| table.regs(regs));
        }

        fn view_registers<'a>(&self, buf: &'a mut [u8]) -> Option<&'a mut [u8]> {
            Some(buf)
        }

        fn view_register<'a>(&self, num: u16, buf: &'a mut [u8]) -> Option<(u16, &'a mut [u8])> {
            Some((num, buf))
        }
    }

    static VECTOR: Type<'_> = Type::vector("v2d", &Type::F64, 2);

    const ARCH: TestArch<'_> = TestArch(
        &[
            // out of order: features don't have to follow the numbering
            Regs::new(4, "pc", 32)
                .with_type(&Type::CODE_PTR)
                .with_role(Role::PC),
            Regs::new(0, "r0 r1", 16).with_group("general"),
        ],
        &[
            Regs::new(0x9000, "s0", 128).with_type(&VECTOR),
            Regs::new(0x8000, "s1", 128)
                .with_type(&Type::U128)
                .with_save_restore(false),
        ],
    );

    fn slot(num: usize, size: usize, on_demand: bool) -> Option<Slot> {
        Some(Slot {
            num,
            size,
            on_demand,
        })
    }

    #[test]
    fn lookup() {
        assert_eq!(validate(&ARCH), Ok(()));
        assert_eq!(view_size(&ARCH), 8);
        assert_eq!(find(&ARCH, 1), slot(1, 2, false));
        assert_eq!(find(&ARCH, 2), None);
        assert_eq!(find_from(&ARCH, 2), slot(4, 4, false));
        assert_eq!(find_from(&ARCH, 5), slot(0x8000, 16, true));
        assert_eq!(find_from(&ARCH, 0x8001), slot(0x9000, 16, true));
        assert_eq!(find_from(&ARCH, 0x9001), None);
    }

    #[test]
    fn xml() {
        let expected = concat!(
            r#"<target version="1.0"><architecture>test</architecture>"#,
            r#"<feature name="a">"#,
            r#"<reg name="pc" bitsize="0x20" regnum="0x4" type="code_ptr" generic="pc"/>"#,
            r#"<reg name="r0" bitsize="0x10" regnum="0x0" group="general"/>"#,
            r#"<reg name="r1" bitsize="0x10" regnum="0x1" group="general"/>"#,
            r#"</feature><feature name="b">"#,
            r#"<vector id="v2d" type="ieee_double" count="0x2"/>"#,
            r#"<reg name="s0" bitsize="0x80" regnum="0x9000" type="v2d" encoding="vector" format="vector-uint8"/>"#,
            r#"<reg name="s1" bitsize="0x80" regnum="0x8000" type="uint128" encoding="vector" format="vector-uint8" save-restore="no"/>"#,
            r#"</feature></target>"#,
        );
        for length in [7, 4096] {
            let xml = read(length, |xml| {
                assert!(write_xml(&ARCH, false, xml.without_cache()));
            });
            assert_eq!(xml, expected);
        }

        let xml = read(4096, |xml| {
            assert!(!write_xml(&ARCH, true, xml.without_cache()));
        });
        let expected = r#"<target version="1.0"><architecture>test</architecture></target>"#;
        assert_eq!(xml, expected);
    }

    #[test]
    fn lldb_info() {
        let info = |num| {
            let mut out = Vec::new();
            write_lldb_info(&ARCH, num, &mut |data| out.extend_from_slice(data))
                .map(|on_demand| (on_demand, String::from_utf8(out).unwrap()))
        };
        let check = |num, on_demand, expected: &str| {
            assert_eq!(info(num), Some((on_demand, expected.into())));
        };
        check(1, false, "name:r1;bitsize:0x0010;");
        check(3, false, "name:reserved;bitsize:8;container-regs:0;");
        check(4, false, "name:pc;bitsize:0x0020;generic:pc;");
        assert_eq!(info(5), None);
        check(
            0x8000,
            true,
            "name:s1;bitsize:0x0080;encoding:vector;format:vector-uint8;",
        );
    }

    #[test]
    fn mistakes() {
        #[track_caller]
        fn check(regs: &[Regs<'_>], on_demand: &[Regs<'_>], expected: &str) {
            let e = validate(&TestArch(regs, on_demand)).unwrap_err();
            assert!(e.contains(expected), "{e}");
        }
        let r0 = Regs::new(0, "r0", 32);
        let twice = Regs::new(1, "r0", 32);
        check(&[r0, twice], &[], "more than one `r0`");
        let same = Regs::new(0, "zero", 32);
        check(&[r0, same], &[], "`zero` and `r0` are both number 0");
        check(&[r0], &[same], "`zero` and `r0` are both number 0");
        let after = Regs::new(2, "after", 32);
        let on_demand = Regs::new(1, "on_demand", 32);
        check(&[r0, after], &[on_demand], "`after` is numbered higher");
        check(&[r0, Regs::new(7, "", 32)], &[], "register 7 doesn't have");
        check(&[Regs::new(0, "a&b", 32)], &[], "isn't a valid name");
        check(&[Regs::new(0, "wide", 128)], &[], "needs a type");
        check(&[Regs::new(0, "none", 0)], &[], "size of zero");
        let ty = r0.with_type(&Type::U64);
        check(&[ty], &[], "`r0` is 32 bits, but `uint64` is 64 bits");
        let bits = [Bits::flag("A", 32)];
        let flags = Type::flags("f", 4, &bits);
        check(&[r0.with_type(&flags)], &[], "don't fit into `f`");
    }
}
