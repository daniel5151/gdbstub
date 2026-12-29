//! Register value types.

use crate::common::xml::XmlWriter;

/// How debuggers interpret and display a register's value.
///
/// There's a constant for each basic type, and you can build everything else on
/// top of them:
///
/// ```
/// use gdbstub::arch::{Bits, Type};
///
/// // displayed as e.g: `[ EL=2 I Z ]`
/// static STATUS: Type<'_> = Type::flags(
///     "status_flags",
///     4,
///     &[
///         Bits::range("EL", 2, 3),
///         Bits::flag("I", 7),
///         Bits::flag("Z", 30),
///     ],
/// );
///
/// // displayed as e.g: `{f32 = {1, 0.5, 0, 0}, u64 = {4539628425454813184, 0}}`
/// static VECTOR: Type<'_> = Type::union(
///     "vector",
///     &[
///         ("f32", &Type::vector("v4f", &Type::F32, 4)),
///         ("u64", &Type::vector("v2u", &Type::U64, 2)),
///     ],
/// );
/// ```
///
/// Types are identified by name, so distinct types must have unique names.
#[derive(Debug, Clone, Copy)]
pub struct Type<'a> {
    pub(super) name: &'a str,
    /// Zero if unknown (e.g: target-dependent pointer widths).
    pub(super) bits: u16,
    pub(super) custom: Option<Custom<'a>>,
}

/// Custom type definition emitted into target description XML.
#[derive(Debug, Clone, Copy)]
pub(super) struct Custom<'a> {
    fields: Fields<'a>,
    // DEVNOTE: instead of a single `match` on `fields`, storing a writer fn
    // per variant lets the linker drop unused XML writers automatically.
    write: fn(&str, &Fields<'_>, &mut XmlWriter<'_>),
}

#[derive(Debug, Clone, Copy)]
enum Fields<'a> {
    Bits(u8, &'a [Bits<'a>]),
    Types(&'a [(&'a str, &'a Type<'a>)]),
    Elements(&'a Type<'a>, u16),
}

/// A single bit or bit range inside [`Type::flags`].
#[derive(Debug, Clone, Copy)]
pub struct Bits<'a> {
    name: &'a str,
    first: u8,
    last: u8,
}

impl<'a> Bits<'a> {
    /// A single flag bit (debuggers display its name when set).
    pub const fn flag(name: &'a str, bit: u8) -> Self {
        Bits::range(name, bit, bit)
    }

    /// An integer field spanning bits `first..=last` (bit 0 is the LSB).
    pub const fn range(name: &'a str, first: u8, last: u8) -> Self {
        Bits { name, first, last }
    }
}

impl Type<'static> {
    const fn basic(name: &'static str, bits: u16) -> Self {
        Type {
            name,
            bits,
            custom: None,
        }
    }

    /// 8-bit signed integer.
    pub const I8: Self = Type::basic("int8", 8);
    /// 16-bit signed integer.
    pub const I16: Self = Type::basic("int16", 16);
    /// 32-bit signed integer.
    pub const I32: Self = Type::basic("int32", 32);
    /// 64-bit signed integer.
    pub const I64: Self = Type::basic("int64", 64);
    /// 128-bit signed integer.
    pub const I128: Self = Type::basic("int128", 128);
    /// 8-bit unsigned integer.
    pub const U8: Self = Type::basic("uint8", 8);
    /// 16-bit unsigned integer.
    pub const U16: Self = Type::basic("uint16", 16);
    /// 32-bit unsigned integer.
    pub const U32: Self = Type::basic("uint32", 32);
    /// 64-bit unsigned integer.
    pub const U64: Self = Type::basic("uint64", 64);
    /// 128-bit unsigned integer.
    pub const U128: Self = Type::basic("uint128", 128);
    /// Half precision float.
    pub const F16: Self = Type::basic("ieee_half", 16);
    /// Half-precision float with the same exponent range as [`F32`](Self::F32).
    pub const BF16: Self = Type::basic("bfloat16", 16);
    /// Single precision float.
    pub const F32: Self = Type::basic("ieee_single", 32);
    /// Double precision float.
    pub const F64: Self = Type::basic("ieee_double", 64);
    /// x87 extended precision float.
    pub const F80: Self = Type::basic("i387_ext", 80);
    /// ARM FPA extended precision float.
    pub const F96: Self = Type::basic("arm_fpa_ext", 96);
    /// Address of code. e.g: a program counter. Debuggers display which
    /// function it points to.
    pub const CODE_PTR: Self = Type::basic("code_ptr", 0);
    /// Address of data. e.g: a stack pointer.
    pub const DATA_PTR: Self = Type::basic("data_ptr", 0);
}

impl<'a> Type<'a> {
    /// A bitfield of flags and small integer fields (e.g: a status register).
    ///
    /// `size` is the total size in bytes (at most 8). Bits not listed in `bits`
    /// are ignored.
    pub const fn flags(name: &'a str, size: u8, bits: &'a [Bits<'a>]) -> Self {
        Type {
            name,
            bits: size as u16 * 8,
            custom: Some(Custom {
                fields: Fields::Bits(size, bits),
                write: write_flags,
            }),
        }
    }

    /// `count` elements of the same type.
    pub const fn vector(name: &'a str, element: &'a Type<'a>, count: u16) -> Self {
        Type {
            name,
            bits: element.bits.saturating_mul(count),
            custom: Some(Custom {
                fields: Fields::Elements(element, count),
                write: write_vector,
            }),
        }
    }

    /// Several ways to look at the same value.
    pub const fn union(name: &'a str, fields: &'a [(&'a str, &'a Type<'a>)]) -> Self {
        let (mut bits, mut i) = (0, 0);
        while i < fields.len() {
            if fields[i].1.bits > bits {
                bits = fields[i].1.bits;
            }
            i += 1;
        }
        Type {
            name,
            bits,
            custom: Some(Custom {
                fields: Fields::Types(fields),
                write: write_union,
            }),
        }
    }

    /// Several values, one after another.
    pub const fn structure(name: &'a str, fields: &'a [(&'a str, &'a Type<'a>)]) -> Self {
        let (mut bits, mut i) = (0u16, 0);
        while i < fields.len() {
            bits = bits.saturating_add(fields[i].1.bits);
            i += 1;
        }
        Type {
            name,
            bits,
            custom: Some(Custom {
                fields: Fields::Types(fields),
                write: write_struct,
            }),
        }
    }

    /// Emit XML definitions for this type and any nested types. No-op for
    /// built-in types.
    // DEVNOTE: shared types may be emitted more than once. Debuggers tolerate
    // duplicate definitions, so deduplicating them isn't worth the overhead.
    pub(super) fn define(&self, xml: &mut XmlWriter<'_>) {
        if let Some(custom) = &self.custom {
            (custom.write)(self.name, &custom.fields, xml)
        }
    }
}

// DEVNOTE: https://sourceware.org/gdb/current/onlinedocs/gdb/Target-Description-Format.html#Types

fn write_flags(name: &str, fields: &Fields<'_>, xml: &mut XmlWriter<'_>) {
    let Fields::Bits(size, bits) = *fields else {
        return;
    };
    xml.raw("<flags id=\"").raw(name);
    xml.raw("\" size=\"").hex(size.into()).raw("\">");
    for bits in bits {
        xml.raw("<field name=\"").raw(bits.name);
        xml.raw("\" start=\"").hex(bits.first.into());
        xml.raw("\" end=\"").hex(bits.last.into()).raw("\"/>");
    }
    xml.raw("</flags>");
}

fn write_vector(name: &str, fields: &Fields<'_>, xml: &mut XmlWriter<'_>) {
    let Fields::Elements(element, count) = *fields else {
        return;
    };
    element.define(xml);
    xml.raw("<vector id=\"").raw(name);
    xml.raw("\" type=\"").raw(element.name);
    xml.raw("\" count=\"").hex(count.into()).raw("\"/>");
}

fn write_union(name: &str, fields: &Fields<'_>, xml: &mut XmlWriter<'_>) {
    write_fields("union", name, fields, xml)
}

fn write_struct(name: &str, fields: &Fields<'_>, xml: &mut XmlWriter<'_>) {
    write_fields("struct", name, fields, xml)
}

fn write_fields(kind: &str, name: &str, fields: &Fields<'_>, xml: &mut XmlWriter<'_>) {
    let Fields::Types(fields) = *fields else {
        return;
    };
    for (_, ty) in fields {
        ty.define(xml);
    }
    xml.raw("<").raw(kind).raw(" id=\"").raw(name).raw("\">");
    for (name, ty) in fields {
        xml.raw("<field name=\"").raw(name);
        xml.raw("\" type=\"").raw(ty.name).raw("\"/>");
    }
    xml.raw("</").raw(kind).raw(">");
}

#[cfg(feature = "alloc")]
impl Type<'_> {
    /// Validate the names of this type and any nested types, and check that
    /// flag bit ranges are valid. Returns the first error found.
    pub(super) fn validate(&self) -> Result<(), alloc::string::String> {
        use alloc::format;

        let name = self.name;
        let check_name = |name: &str| match name.contains(['<', '>', '&', '"']) {
            true => Err(format!("`{name}` isn't a valid name")),
            false => Ok(()),
        };
        check_name(name)?;
        match self.custom.map(|custom| custom.fields) {
            None => {}
            Some(Fields::Elements(element, _)) => element.validate()?,
            Some(Fields::Types(fields)) => {
                for (name, ty) in fields {
                    check_name(name)?;
                    ty.validate()?;
                }
            }
            Some(Fields::Bits(size, bits)) => {
                if size > 8 {
                    return Err(format!("`{name}` is larger than 8 bytes"));
                }
                for Bits { name, first, last } in bits {
                    check_name(name)?;
                    if first > last || u16::from(*last) >= self.bits {
                        return Err(format!(
                            "bits {first} to {last} (`{name}`) don't fit into `{}`",
                            self.name
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(all(test, feature = "alloc"))]
mod tests {
    use super::*;
    use crate::common::xml::tests::read;

    static V4F: Type<'_> = Type::vector("v4f", &Type::F32, 4);
    static VEC: Type<'_> = Type::union("vec", &[("f32", &V4F), ("u128", &Type::U128)]);

    #[track_caller]
    fn check(ty: Type<'_>, bits: u16, expected: &str) {
        assert_eq!(ty.validate(), Ok(()));
        assert_eq!(ty.bits, bits);
        assert_eq!(read(4096, |xml| ty.define(xml.without_cache())), expected);
    }

    #[test]
    fn define() {
        check(Type::CODE_PTR, 0, "");
        check(
            Type::flags("f", 4, &[Bits::flag("Z", 30), Bits::range("EL", 2, 3)]),
            32,
            concat!(
                r#"<flags id="f" size="0x4"><field name="Z" start="0x1e" end="0x1e"/>"#,
                r#"<field name="EL" start="0x2" end="0x3"/></flags>"#,
            ),
        );
        check(
            VEC,
            128,
            concat!(
                r#"<vector id="v4f" type="ieee_single" count="0x4"/>"#,
                r#"<union id="vec"><field name="f32" type="v4f"/>"#,
                r#"<field name="u128" type="uint128"/></union>"#,
            ),
        );
        check(
            Type::structure("s", &[("a", &Type::U8), ("b", &Type::U16)]),
            24,
            concat!(
                r#"<struct id="s"><field name="a" type="uint8"/>"#,
                r#"<field name="b" type="uint16"/></struct>"#,
            ),
        );
    }

    #[test]
    fn mistakes() {
        #[track_caller]
        fn check(ty: Type<'_>, expected: &str) {
            let e = ty.validate().unwrap_err();
            assert!(e.contains(expected), "{e}");
        }
        check(Type::flags("f", 4, &[Bits::flag("A", 32)]), "don't fit");
        check(Type::flags("f", 4, &[Bits::range("A", 3, 2)]), "don't fit");
        check(Type::flags("f", 9, &[]), "larger than 8 bytes");
        check(Type::vector("a&b", &Type::U8, 2), "isn't a valid name");
        check(Type::union("u", &[("\"", &Type::U8)]), "isn't a valid name");
    }
}
