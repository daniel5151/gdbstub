//! `#[registers]`

use proc_macro2::Ident;
use proc_macro2::Span;
use proc_macro2::TokenStream;
use quote::format_ident;
use quote::quote;
use syn::Error;
use syn::Expr;
use syn::Fields;
use syn::ItemStruct;
use syn::LitBool;
use syn::LitInt;
use syn::LitStr;
use syn::Result;
use syn::Token;
use syn::Type;
use syn::ext::IdentExt;
use syn::parse::ParseStream;
use syn::parse::Parser;
use syn::spanned::Spanned;

/// `#[registers(feature = "...")]`
struct BlockAttr {
    feature: LitStr,
}

/// `#[reg(...)]`
#[derive(Default)]
struct RegAttr {
    num: Option<LitInt>,
    names: Option<LitStr>,
    ty: Option<Expr>,
    group: Option<LitStr>,
    save_restore: Option<LitBool>,
    role: Option<Expr>,
    feature: Option<LitStr>,
}

/// Parse `key = value, ...`
fn parse_args(
    input: ParseStream<'_>,
    mut arg: impl FnMut(&Ident, ParseStream<'_>) -> Result<bool>,
) -> Result<()> {
    let mut seen: Vec<Ident> = vec![];
    while !input.is_empty() {
        // `type` is a keyword
        let key = input.call(Ident::parse_any)?;
        if seen.contains(&key) {
            return Err(Error::new(key.span(), format!("duplicate `{key}`")));
        }
        input.parse::<Token![=]>()?;
        if !arg(&key, input)? {
            return Err(Error::new(key.span(), format!("unknown argument `{key}`")));
        }
        seen.push(key);
        if !input.is_empty() {
            input.parse::<Token![,]>()?;
        }
    }
    Ok(())
}

impl BlockAttr {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let mut feature = None;
        parse_args(input, |key, input| {
            match key.to_string().as_str() {
                "feature" => feature = Some(input.parse()?),
                _ => return Ok(false),
            }
            Ok(true)
        })?;
        let missing = |arg| Error::new(Span::call_site(), format!("missing `{arg} = ...`"));
        Ok(BlockAttr {
            feature: feature.ok_or_else(|| missing("feature"))?,
        })
    }
}

impl RegAttr {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let mut attr = RegAttr::default();
        parse_args(input, |key, input| {
            match key.to_string().as_str() {
                "num" => attr.num = Some(input.parse()?),
                "names" => attr.names = Some(input.parse()?),
                "type" => attr.ty = Some(input.parse()?),
                "group" => attr.group = Some(input.parse()?),
                "save_restore" => attr.save_restore = Some(input.parse()?),
                "role" => attr.role = Some(input.parse()?),
                "feature" => attr.feature = Some(input.parse()?),
                _ => return Ok(false),
            }
            Ok(true)
        })?;
        Ok(attr)
    }
}

/// One of the struct's fields.
struct Field {
    /// Type of a single register.
    reg_ty: Type,
    is_array: bool,
    first: u16,
    names: Vec<String>,
    variant: Ident,
    attr: RegAttr,
}

/// `[T; 4]` -> `(T, Some(4))`
fn split_array(ty: &Type) -> Result<(Type, Option<u16>)> {
    let Type::Array(array) = ty else {
        return Ok((ty.clone(), None));
    };
    match &array.len {
        Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Int(len),
            ..
        }) => Ok(((*array.elem).clone(), Some(len.base10_parse()?))),
        len => Err(Error::new(len.span(), "has to be a literal")),
    }
}

/// Expand `ymm{}h` or `ymm{16..}h`.
fn expand_pattern(names: &LitStr, count: u16) -> Result<Option<Vec<String>>> {
    let value = names.value();
    let Some((prefix, rest)) = value.split_once('{') else {
        return Ok(None);
    };
    let err = || Error::new(names.span(), "expected `{}` or `{first..}`");
    let (first, suffix) = rest.split_once('}').ok_or_else(err)?;
    let first: u16 = match first {
        "" => 0,
        _ => (first.strip_suffix("..").and_then(|n| n.parse().ok())).ok_or_else(err)?,
    };
    if suffix.contains('{') || value.contains(' ') {
        return Err(Error::new(names.span(), "only one pattern is supported"));
    }
    let name = |i| format!("{prefix}{}{suffix}", first + i);
    Ok(Some((0..count).map(name).collect()))
}

/// Name of the generated enum: `Core` -> `CoreRegister`
// DEVNOTE: `format_ident!` only uses the span of `prefix` if it's an explicit
// argument. Errors would point to the macro instead of the struct otherwise.
pub(crate) fn enum_name(prefix: &Ident) -> Ident {
    format_ident!("{}Register", prefix)
}

/// `fs_base` -> `FsBase`
pub(crate) fn camel_case(ident: &Ident) -> Ident {
    let ident = ident.unraw();
    let mut out = String::new();
    for word in ident.to_string().split('_') {
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    Ident::new(&out, ident.span())
}

impl Field {
    /// Removes the `#[reg(...)]` attribute.
    fn parse(field: &mut syn::Field, next: u16) -> Result<Field> {
        let mut attr = RegAttr::default();
        if let Some(i) = field.attrs.iter().position(|a| a.path().is_ident("reg")) {
            attr = field.attrs.remove(i).parse_args_with(RegAttr::parse)?;
        }

        let ident = field.ident.clone().ok_or_else(|| {
            Error::new(field.span(), "tuple structs aren't supported") // unreachable
        })?;
        let (reg_ty, len) = split_array(&field.ty)?;

        let first = match &attr.num {
            None => next,
            Some(num) => {
                let first: u16 = num.base10_parse()?;
                if first < next {
                    let msg = "fields have to be in the order that they're numbered in";
                    return Err(Error::new(num.span(), msg));
                }
                first
            }
        };

        let name = ident.unraw().to_string();
        let names = match (&attr.names, len) {
            (None, None) => vec![name],
            (None, Some(len)) => (0..len).map(|i| format!("{name}{i}")).collect(),
            (Some(names), len) => {
                let len = len.unwrap_or(1);
                let list = match expand_pattern(names, len)? {
                    Some(list) => list,
                    None => names.value().split_whitespace().map(Into::into).collect(),
                };
                if list.len() != usize::from(len) {
                    let msg = format!("expected {len} name(s), found {}", list.len());
                    return Err(Error::new(names.span(), msg));
                }
                list
            }
        };
        if names.is_empty() || names.len() > 256 {
            let msg = "arrays need to have between 1 and 256 elements";
            return Err(Error::new(field.ty.span(), msg));
        }
        if first.checked_add(names.len() as u16).is_none() {
            return Err(Error::new(field.span(), "number is too large"));
        }

        Ok(Field {
            reg_ty,
            is_array: len.is_some(),
            first,
            names,
            variant: camel_case(&ident),
            attr,
        })
    }

    fn count(&self) -> u16 {
        self.names.len() as u16
    }

    fn doc(&self) -> String {
        match self.names.as_slice() {
            [first, .., last] => format!("`{first}` - `{last}`"),
            names => format!("`{}`", names.concat()),
        }
    }

    /// Whether `next` can be merged into this `Regs` entry (differs only in
    /// name and consecutive number).
    fn is_similar(&self, next: &Field) -> bool {
        let key = |field: &Field| {
            let (reg_ty, attr) = (&field.reg_ty, &field.attr);
            let RegAttr {
                ty,
                group,
                save_restore,
                ..
            } = attr;
            quote!(#reg_ty, #ty, #group, #save_restore).to_string()
        };
        self.first + self.count() == next.first
            && self.attr.role.is_none()
            && next.attr.role.is_none()
            && key(self) == key(next)
    }

    /// Emit a `Regs` entry covering this field and all `similar` followers.
    fn regs(&self, similar: &[&Field]) -> TokenStream {
        let Field { first, reg_ty, .. } = self;
        let names = similar.iter().flat_map(|field| &field.names);
        let names: Vec<_> = self.names.iter().chain(names).map(String::as_str).collect();
        let names = names.join(" ");
        let ty = self.attr.ty.iter();
        let group = self.attr.group.iter();
        let save_restore = self.attr.save_restore.iter();
        let role = self.attr.role.iter();
        quote! {
            ::gdbstub::arch::Regs::new(
                #first,
                #names,
                <#reg_ty as ::gdbstub::arch::typed::RegisterType>::BITS,
            )
            #(.with_type(&#ty))*
            #(.with_group(#group))*
            #(.with_save_restore(#save_restore))*
            #(.with_role(#role))*
        }
    }

    /// Match arm that evaluates to the size of each register.
    fn arm_size(&self) -> TokenStream {
        let Field { first, reg_ty, .. } = self;
        let last = first + (self.count() - 1);
        quote! { #first..=#last => ::core::mem::size_of::<#reg_ty>(), }
    }

    /// Whether `self` and `next` are consecutive scalar registers of the same
    /// type.
    fn is_run(&self, next: &Field) -> bool {
        let (a, b) = (&self.reg_ty, &next.reg_ty);
        !self.is_array
            && !next.is_array
            && self.first + 1 == next.first
            && quote!(#a).to_string() == quote!(#b).to_string()
    }

    /// Match arm that turns a number and a buffer into the register enum.
    // DEVNOTE: `view` checks the size. Doing so once per run instead of once
    // per field saves ~300 bytes for x86 (on 32-bit hosts).
    fn arm_view(run: &[Field], reg: &Ident) -> TokenStream {
        let Some((last, others)) = run.split_last() else {
            return quote!();
        };
        let Field { first, variant, .. } = last;
        let view = typed("view");
        if last.is_array {
            let last = first + (last.count() - 1);
            let index = quote!(::gdbstub::arch::typed::RegIndex::from_raw((num - #first) as u8));
            return quote! { #first..=#last => #reg::#variant(#index, #view(buf)?), };
        }
        let Some(start) = others.first().map(|field| field.first) else {
            return quote! { #first => #reg::#variant(#view(buf)?), };
        };
        let others = others.iter().map(|field| {
            let Field { first, variant, .. } = field;
            quote!(#first => #reg::#variant(val),)
        });
        quote! {
            #start..=#first => {
                let val = #view(buf)?;
                match num {
                    #(#others)*
                    _ => #reg::#variant(val),
                }
            }
        }
    }

    /// Match arm that turns the register enum into a number.
    fn arm_num(&self) -> TokenStream {
        let Field { first, variant, .. } = self;
        match self.is_array {
            true => quote! { Self::#variant(i, _) => #first + i.get() as u16, },
            false => quote! { Self::#variant(_) => #first, },
        }
    }

    /// Pattern that binds the value of the register enum to `val`.
    fn pat_value(&self) -> TokenStream {
        let variant = &self.variant;
        match self.is_array {
            true => quote!(Self::#variant(_, val)),
            false => quote!(Self::#variant(val)),
        }
    }
}

pub(crate) fn expand(attr: TokenStream, item: TokenStream) -> Result<TokenStream> {
    let attr = Parser::parse2(BlockAttr::parse, attr)?;
    let mut item: ItemStruct = syn::parse2(item)?;
    let Fields::Named(named) = &mut item.fields else {
        return Err(Error::new(item.ident.span(), "expected named fields"));
    };

    let (mut fields, mut errors) = (vec![], None::<Error>);
    let mut next = 0;
    for field in &mut named.named {
        match Field::parse(field, next) {
            Ok(parsed) => {
                next = parsed.first + parsed.count();
                let doc = parsed.doc();
                field.attrs.insert(0, syn::parse_quote!(#[doc = ""]));
                field.attrs.insert(0, syn::parse_quote!(#[doc = #doc]));
                fields.push(parsed);
            }
            Err(e) => match &mut errors {
                Some(errors) => errors.combine(e),
                None => errors = Some(e),
            },
        }
    }
    if let Some(e) = errors {
        return Err(e);
    }
    let (Some(first), Some(last)) = (fields.first(), fields.last()) else {
        return Err(Error::new(item.ident.span(), "there aren't any registers"));
    };
    let (first, last) = (first.first, last.first + (last.count() - 1));

    // features keep their order of first appearance
    let mut features: Vec<(String, Vec<&Field>)> = vec![];
    for field in &fields {
        let name = field.attr.feature.as_ref().unwrap_or(&attr.feature).value();
        match features.iter_mut().find(|(other, _)| *other == name) {
            Some((_, fields)) => fields.push(field),
            None => features.push((name, vec![field])),
        }
    }
    let features = features.iter().map(|(name, fields)| {
        let regs = fields
            .chunk_by(|a, b| a.is_similar(b))
            .filter_map(|similar| Some(similar.split_first()?.0.regs(&similar[1..])));
        quote! {
            ::gdbstub::arch::Feature {
                name: #name,
                regs: &[#(#regs),*],
            }
        }
    });

    let (ident, vis) = (&item.ident, &item.vis);
    let reg = &enum_name(ident);
    let (impl_generics, ty_generics, where_clause) = item.generics.split_for_impl();

    // struct generics plus `'a` for the value references
    let mut reg_generics = item.generics.clone();
    reg_generics.params.insert(0, syn::parse_quote!('a));
    let (reg_impl_generics, reg_ty_generics, _) = reg_generics.split_for_impl();
    let bounds = where_clause
        .map(|w| w.predicates.iter())
        .into_iter()
        .flatten();
    let bounds: Vec<_> = bounds.collect();
    let reg_doc = format!("Single register from [`{ident}`] paired with its value.");
    let reg_variants = fields.iter().map(|field| {
        let (doc, variant, reg_ty) = (field.doc(), &field.variant, &field.reg_ty);
        let n = usize::from(field.count());
        let index = field
            .is_array
            .then(|| quote!(::gdbstub::arch::typed::RegIndex<#n>,));
        quote! {
            #[doc = #doc]
            #variant(#index &'a mut #reg_ty),
        }
    });
    let size = fields.iter().map(Field::arm_size);
    let view = fields
        .chunk_by(Field::is_run)
        .map(|run| Field::arm_view(run, reg));
    let nums = fields.iter().map(Field::arm_num);
    let values: Vec<_> = fields.iter().map(Field::pat_value).collect();
    let register = quote!(::gdbstub::arch::Register);
    let as_bytes = typed("as_bytes");
    let zerocopy = quote!(::gdbstub::arch::typed::__private::zerocopy);

    Ok(quote! {
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq,
            #zerocopy::FromBytes,
            #zerocopy::IntoBytes,
            #zerocopy::KnownLayout,
            #zerocopy::Immutable,
            #zerocopy::Unaligned,
        )]
        #[zerocopy(crate = "gdbstub::arch::typed::__private::zerocopy")]
        #[repr(C)]
        #item

        impl #impl_generics ::gdbstub::arch::typed::RegisterBlock for #ident #ty_generics
        where
            Self: #zerocopy::FromBytes
                + #zerocopy::IntoBytes
                + #zerocopy::KnownLayout
                + #zerocopy::Unaligned,
            #(#bounds,)*
        {
            const FEATURES: &'static [::gdbstub::arch::Feature<'static>] = &[
                #(#features),*
            ];
            const NUMBERS: ::core::ops::RangeInclusive<u16> = #first..=#last;

            type Register<'a> = #reg #reg_ty_generics;

            fn register_size(num: u16) -> Option<usize> {
                Some(match num {
                    #(#size)*
                    _ => return None,
                })
            }

            fn view_register(num: u16, buf: &mut [u8]) -> Result<Self::Register<'_>, &mut [u8]> {
                Ok(match num {
                    #(#view)*
                    _ => return Err(buf),
                })
            }
        }

        impl #impl_generics Default for #ident #ty_generics
        where
            Self: #zerocopy::FromZeros,
            #(#bounds,)*
        {
            /// All registers set to zero.
            fn default() -> Self {
                #zerocopy::FromZeros::new_zeroed()
            }
        }

        #[doc = #reg_doc]
        #[derive(Debug)]
        #vis enum #reg #reg_generics #where_clause {
            #(#reg_variants)*
        }

        impl #reg_impl_generics #register for #reg #reg_ty_generics #where_clause {
            fn num(&self) -> u16 {
                match self { #(#nums)* }
            }

            fn as_bytes(&self) -> &[u8] {
                match self { #(#values => #as_bytes(&**val),)* }
            }
        }
    })
}

// used by `view`
pub(crate) fn typed(name: &str) -> TokenStream {
    let name = format_ident!("{name}");
    quote!(::gdbstub::arch::typed::#name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expand_fields(fields: TokenStream) -> Result<String> {
        let attr = quote!(feature = "f");
        expand(attr, quote!(struct Test { #fields })).map(|out| out.to_string())
    }

    #[test]
    fn names() {
        let pattern = |names: &str, count| {
            let names = LitStr::new(names, Span::call_site());
            expand_pattern(&names, count).map(|names| names.map(|names| names.join(" ")))
        };
        assert_eq!(pattern("ymm{}h", 2).unwrap().unwrap(), "ymm0h ymm1h");
        assert_eq!(pattern("x{9..}", 2).unwrap().unwrap(), "x9 x10");
        assert!(pattern("zero ra", 2).unwrap().is_none());
        assert!(pattern("x{9}", 2).is_err());
        assert!(pattern("x{", 2).is_err());
    }

    /// Adjacent fields differing only in name merge into a single `Regs` entry.
    #[test]
    fn similar() {
        let out = expand_fields(quote! {
            a: U32, b: [U32; 2],
            #[reg(num = 8)] c: U32,
            #[reg(type = T)] d: U32, #[reg(type = T)] e: U32,
            f: U64,
            #[reg(save_restore = false)] g: U64, #[reg(save_restore = false)] h: U64,
        });
        let out = out.unwrap();
        for names in ["a b0 b1", "c", "d e", "f", "g h"] {
            assert!(out.contains(&format!(", \"{names}\" ,")), "{names}: {out}");
        }
    }

    #[test]
    fn mistakes() {
        #[track_caller]
        fn check(fields: TokenStream, expected: &str) {
            let e = expand_fields(fields).unwrap_err().to_string();
            assert!(e.contains(expected), "{e}");
        }
        check(
            quote!(a: U32, #[reg(num = 0)] b: U32),
            "in the order that they're numbered in",
        );
        check(quote!(#[reg(nun = 0)] a: U32), "unknown argument `nun`");
        check(quote!(#[reg(num = 0, num = 1)] a: U32), "duplicate `num`");
        check(quote!(#[reg(save_restore = "no")] a: U32), "boolean");
        check(
            quote!(#[reg(names = "a b c")] a: [U32; 2]),
            "expected 2 name(s), found 3",
        );
        check(quote!(a: [U32; N]), "has to be a literal");
        check(quote!(a: [U32; 300]), "between 1 and 256");
        check(quote!(#[reg(num = 65535)] a: [U32; 2]), "too large");
        check(quote!(), "there aren't any registers");
    }
}
