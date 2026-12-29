//! `#[derive(RegisterView)]`

use crate::block::camel_case;
use crate::block::enum_name;
use crate::block::typed;
use proc_macro2::Ident;
use proc_macro2::TokenStream;
use quote::quote;
use syn::Attribute;
use syn::Error;
use syn::Expr;
use syn::ExprClosure;
use syn::Fields;
use syn::GenericArgument;
use syn::ItemStruct;
use syn::Lifetime;
use syn::Pat;
use syn::PathArguments;
use syn::Result;
use syn::Token;
use syn::Type;
use syn::TypePath;
use syn::parse::ParseStream;
use syn::spanned::Spanned;

/// `|arch| ...`
struct Closure {
    arg: Pat,
    body: Expr,
}

impl Closure {
    fn new(closure: ExprClosure) -> Result<Closure> {
        match closure.inputs.first() {
            Some(arg) if closure.inputs.len() == 1 => Ok(Closure {
                arg: arg.clone(),
                body: *closure.body,
            }),
            _ => Err(Error::new(closure.span(), "expected `|arch| ...`")),
        }
    }

    // DEVNOTE: expanded inline instead of calling the closure so rustc doesn't
    // fail to infer the closure parameter type
    fn eval(&self) -> TokenStream {
        let Closure { arg, body } = self;
        quote!({ let #arg = arch; #body })
    }
}

/// `#[view(include = |arch| ...)]` or `#[view(regs = |arch| ...)]`
#[derive(Default)]
struct FieldAttr {
    include: Option<Closure>,
    regs: Option<Closure>,
}

impl FieldAttr {
    fn parse(attrs: &[Attribute]) -> Result<FieldAttr> {
        let mut attr = FieldAttr::default();
        for a in attrs.iter().filter(|a| a.path().is_ident("view")) {
            a.parse_args_with(|input: ParseStream<'_>| {
                let key: Ident = input.parse()?;
                let arg = match key.to_string().as_str() {
                    "include" => &mut attr.include,
                    "regs" => &mut attr.regs,
                    _ => return Err(Error::new(key.span(), "expected `include` or `regs`")),
                };
                input.parse::<Token![=]>()?;
                *arg = Some(Closure::new(input.parse()?)?);
                Ok(())
            })?;
        }
        Ok(attr)
    }
}

/// Parsed kind of a `RegisterView` struct field.
enum FieldType<'a> {
    /// `&'a mut T`
    Always(&'a Type),
    /// `Option<&'a mut T>`
    Optional(&'a Type),
    /// `MaybeOnDemand<&'a mut T>`
    MaybeOnDemand(&'a Type),
    /// `OnDemandBlock<T>`
    OnDemand(&'a Type),
    /// `OnDemandById<Id, V>`
    Listed(&'a Type, &'a Type),
}

impl<'a> FieldType<'a> {
    fn parse(ty: &'a Type) -> Result<FieldType<'a>> {
        let parsed = match ty {
            Type::Reference(ty) if ty.mutability.is_some() => Some(FieldType::Always(&ty.elem)),
            Type::Path(ty) => ty.path.segments.last().and_then(|last| {
                let PathArguments::AngleBracketed(args) = &last.arguments else {
                    return None;
                };
                let args: Vec<_> = args.args.iter().collect();
                match (last.ident.to_string().as_str(), &args[..]) {
                    ("Option", [GenericArgument::Type(Type::Reference(ty))])
                        if ty.mutability.is_some() =>
                    {
                        Some(FieldType::Optional(&ty.elem))
                    }
                    ("MaybeOnDemand", [GenericArgument::Type(Type::Reference(ty))])
                        if ty.mutability.is_some() =>
                    {
                        Some(FieldType::MaybeOnDemand(&ty.elem))
                    }
                    ("OnDemandBlock", [GenericArgument::Type(ty)]) => Some(FieldType::OnDemand(ty)),
                    ("OnDemandById", [GenericArgument::Type(id), GenericArgument::Type(value)]) => {
                        Some(FieldType::Listed(id, value))
                    }
                    _ => None,
                }
            }),
            _ => None,
        };
        parsed.ok_or_else(|| {
            let msg = "expected `&'a mut T`, `Option<&'a mut T>`, \
                       `MaybeOnDemand<&'a mut T>`, `OnDemandBlock<T>`, or `OnDemandById<Id, V>`";
            Error::new(ty.span(), msg)
        })
    }
}

/// Code fragments contributed by one field to each `RegisterView` method.
struct Field {
    /// Describe the registers.
    describe: TokenStream,
    /// Add the size of all registers to `size`.
    add_size: TokenStream,
    /// Take the registers from the start of `buf`.
    take: TokenStream,
    /// Return the size of register `num`, if it's one of these.
    find_size: TokenStream,
    /// Return register `num`, if it's one of these.
    view: TokenStream,
}

impl Field {
    /// `include` evaluates to an `Include`.
    fn block(block: &Type, include: &TokenStream, ctor: &TokenStream) -> Field {
        let (block_trait, inc) = (typed("RegisterBlock"), typed("Include"));
        let (describe, take) = (typed("describe"), typed("take"));
        Field {
            describe: quote!(#describe::<#block>(#include, table);),
            add_size: quote! {
                if #include == #inc::Yes {
                    size += ::core::mem::size_of::<#block>();
                }
            },
            take: quote!(#take::<#block>(&mut buf)?),
            find_size: quote! {
                if #include != #inc::No
                    && let Some(size) = <#block as #block_trait>::register_size(num)
                {
                    return Some(size);
                }
            },
            // DEVNOTE: `buf` is threaded back via `Err` so the borrow checker
            // allows returning a borrow of `buf` in the `Ok` branch only
            view: quote! {
                if #include != #inc::No {
                    match <#block as #block_trait>::view_register(num, buf) {
                        Ok(reg) => return Some(#ctor(reg)),
                        Err(unused) => buf = unused,
                    }
                }
            },
        }
    }

    /// Same as `block`, but `None` unless the registers are in the buffer.
    fn optional(block: &Type, include: &TokenStream, ctor: &TokenStream) -> Field {
        let inc = typed("Include");
        let field = Field::block(block, include, ctor);
        let take = &field.take;
        Field {
            take: quote! {
                match #include {
                    #inc::Yes => Some(#take),
                    _ => None,
                }
            },
            ..field
        }
    }

    /// Same as `optional`, but the registers may also be on-demand.
    fn maybe_on_demand(block: &Type, include: &TokenStream, ctor: &TokenStream) -> Field {
        let maybe = typed("MaybeOnDemand");
        let field = Field::optional(block, include, ctor);
        let take = &field.take;
        Field {
            take: quote!(#maybe::new(#take)),
            ..field
        }
    }

    /// Same as `block`, but the registers are never part of the buffer.
    fn on_demand(block: &Type, include: &TokenStream, ctor: &TokenStream) -> Field {
        let on_demand = typed("OnDemandBlock");
        Field {
            add_size: quote!(),
            take: quote!(#on_demand::placeholder()),
            ..Field::block(block, include, ctor)
        }
    }

    /// `regs` evaluates to a list of IDs and names.
    fn listed(id: &Type, value: &Type, regs: &TokenStream, ctor: &TokenStream) -> Field {
        let (describe, find) = (typed("describe_list"), typed("find_in_list"));
        let (view, on_demand) = (typed("view"), typed("OnDemandById"));
        Field {
            describe: quote!(#describe::<#id, #value>(#regs, table);),
            add_size: quote!(),
            take: quote!(#on_demand::placeholder()),
            find_size: quote! {
                if #find::<#id>(#regs, num).is_some() {
                    return Some(::core::mem::size_of::<#value>());
                }
            },
            view: quote! {
                if let Some(id) = #find::<#id>(#regs, num) {
                    return Some(#ctor(id, #view(buf).ok()?));
                }
            },
        }
    }
}

/// Builds `Arch::Register`, with one variant per register group.
struct Groups {
    /// Name of the generated enum (or alias).
    reg: Ident,
    /// When there is only a single group, emit a type alias instead of a
    /// single-variant wrapper enum.
    single: bool,
    variants: Vec<Variant>,
}

struct Variant {
    docs: Vec<Attribute>,
    name: Ident,
    kind: VariantKind,
}

#[allow(clippy::large_enum_variant)]
enum VariantKind {
    /// Wraps the enum generated by `#[registers]`.
    Block(Type),
    /// Holds a `RegisterId` and a mutable value reference.
    Listed(Type, Type),
}

/// Type of the enum that `#[registers]` generates:
/// `riscv::Core<W>` -> `riscv::CoreRegister<'a, W>`
fn block_enum(block: &Type, lifetime: &Lifetime) -> Result<TypePath> {
    let err = || Error::new(block.span(), "expected the name of a struct");
    let Type::Path(path) = block else {
        return Err(err());
    };
    let mut reg = path.clone();
    let last = reg.path.segments.last_mut().ok_or_else(err)?;
    last.ident = enum_name(&last.ident);
    match &mut last.arguments {
        PathArguments::AngleBracketed(args) => {
            args.args
                .insert(0, GenericArgument::Lifetime(lifetime.clone()));
        }
        args => *args = PathArguments::AngleBracketed(syn::parse_quote!(<#lifetime>)),
    }
    Ok(reg)
}

impl Groups {
    fn new(ident: &Ident, single: bool) -> Result<Groups> {
        let name = ident.to_string();
        let prefix = name.strip_suffix("Registers").ok_or_else(|| {
            let msg = "has to be named `...Registers`, which is what the name of `...Register` \
                       is based on";
            Error::new(ident.span(), msg)
        })?;
        let reg = match prefix {
            "" => Ident::new("Register", ident.span()),
            prefix => enum_name(&Ident::new(prefix, ident.span())),
        };
        Ok(Groups {
            reg,
            single,
            variants: vec![],
        })
    }

    /// `core: &'a mut RiscvCore` -> `Core(..)`
    ///
    /// Returns the constructor path wrapping this group's register into
    /// `Arch::Register`.
    fn push(&mut self, name: &Ident, attrs: &[Attribute], kind: VariantKind) -> TokenStream {
        let docs = attrs.iter().filter(|a| a.path().is_ident("doc")).cloned();
        let name = camel_case(name);
        self.variants.push(Variant {
            docs: docs.collect(),
            name: name.clone(),
            kind,
        });
        let reg = &self.reg;
        match self.single {
            true => quote!(),
            false => quote!(#reg::#name),
        }
    }

    fn expand(&self, item: &ItemStruct, lifetime: &Lifetime) -> Result<TokenStream> {
        let reg = &self.reg;
        let (ident, vis, generics) = (&item.ident, &item.vis, &item.generics);
        let doc = format!("Single register from [`{ident}`] paired with its value.");
        if let (
            true,
            [
                Variant {
                    kind: VariantKind::Block(block),
                    ..
                },
            ],
        ) = (self.single, &self.variants[..])
        {
            let ty = block_enum(block, lifetime)?;
            // bounds on type aliases aren't enforced and trigger a warning
            let mut generics = generics.clone();
            generics.where_clause = None;
            for param in generics.type_params_mut() {
                param.colon_token = None;
                param.bounds.clear();
            }
            return Ok(quote! {
                #[doc = #doc]
                #vis type #reg #generics = #ty;
            });
        }

        let arch_mod = quote!(::gdbstub::arch);
        let (register, as_bytes) = (quote!(#arch_mod::Register), typed("as_bytes"));
        let (mut regs, mut nums, mut bytes) = (vec![], vec![], vec![]);
        for Variant { docs, name, kind } in &self.variants {
            match kind {
                VariantKind::Block(block) => {
                    let ty = block_enum(block, lifetime)?;
                    regs.push(quote!(#(#docs)* #name(#ty),));
                    nums.push(quote!(Self::#name(reg) => #register::num(reg),));
                    bytes.push(quote!(Self::#name(reg) => #register::as_bytes(reg),));
                }
                VariantKind::Listed(id, value) => {
                    let id_trait = typed("RegisterId");
                    regs.push(quote!(#(#docs)* #name(#id, &#lifetime mut #value),));
                    nums.push(quote!(Self::#name(id, _) => #id_trait::num(*id),));
                    bytes.push(quote!(Self::#name(_, val) => #as_bytes(&**val),));
                }
            }
        }
        let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
        Ok(quote! {
            #[doc = #doc]
            #[derive(Debug)]
            #[non_exhaustive]
            #vis enum #reg #generics #where_clause { #(#regs)* }

            impl #impl_generics #register for #reg #ty_generics #where_clause {
                fn num(&self) -> u16 {
                    match self { #(#nums)* }
                }

                fn as_bytes(&self) -> &[u8] {
                    match self { #(#bytes)* }
                }
            }
        })
    }
}

pub(crate) fn expand(item: TokenStream) -> Result<TokenStream> {
    let item: ItemStruct = syn::parse2(item)?;
    let ident = &item.ident;

    let mut arch = None::<Type>;
    for attr in item.attrs.iter().filter(|a| a.path().is_ident("view")) {
        arch = Some(attr.parse_args_with(|input: ParseStream<'_>| {
            match input.parse::<Ident>()? {
                key if key == "arch" => input.parse::<Token![=]>()?,
                key => return Err(Error::new(key.span(), "expected `arch = ...`")),
            };
            input.parse()
        })?);
    }
    let Some(lifetime) = item.generics.lifetimes().next() else {
        return Err(Error::new(ident.span(), "expected a lifetime"));
    };
    let lifetime = &lifetime.lifetime;

    let Fields::Named(named) = &item.fields else {
        return Err(Error::new(ident.span(), "expected named fields"));
    };
    let (inc, block_trait) = (typed("Include"), typed("RegisterBlock"));
    let mut types = vec![];
    for field in &named.named {
        if let Some(name) = &field.ident {
            types.push((field, name, FieldType::parse(&field.ty)?));
        }
    }
    let single = matches!(types[..], [(_, _, FieldType::Always(_))]);
    let mut groups = Groups::new(ident, single)?;
    let (mut names, mut blocks, mut fields) = (vec![], vec![], vec![]);
    let mut placeholders = vec![];
    for (field, name, ty) in &types {
        let err = |msg: &str| Err(Error::new(field.ty.span(), msg));
        let FieldAttr { include, regs } = FieldAttr::parse(&field.attrs)?;
        if (include.is_some() || regs.is_some()) && arch.is_none() {
            let msg = "depends on the `Arch`, which is missing: add `#[view(arch = ...)]` to the \
                       struct";
            return err(msg);
        }
        let include = include.map(|closure| closure.eval());

        names.push(name);
        if let FieldType::OnDemand(_) | FieldType::Listed(..) = ty {
            placeholders.push(name);
        }
        fields.push(match *ty {
            FieldType::Always(block)
            | FieldType::Optional(block)
            | FieldType::MaybeOnDemand(block)
            | FieldType::OnDemand(block) => {
                if regs.is_some() {
                    return err("`regs` is only used for `OnDemandById<Id, V>`");
                }
                blocks.push(block);
                let kind = VariantKind::Block(block.clone());
                let ctor = groups.push(name, &field.attrs, kind);
                match (ty, include) {
                    (FieldType::Always(_), None) => Field::block(block, &quote!(#inc::Yes), &ctor),
                    (FieldType::Always(_), Some(_)) => {
                        return err(
                            "has to be an `Option` or `MaybeOnDemand`, as it's not always there",
                        );
                    }
                    (FieldType::OnDemand(_), include) => {
                        let include = match include {
                            Some(include) => quote!(#inc::on_demand_if(#include)),
                            None => quote!(#inc::OnDemand),
                        };
                        Field::on_demand(block, &include, &ctor)
                    }
                    (FieldType::Optional(_), Some(include)) => {
                        Field::optional(block, &quote!(#inc::yes_if(#include)), &ctor)
                    }
                    (_, Some(include)) => {
                        // the explicit type makes rustc point at the closure if
                        // it returns something else
                        let include = quote!({ let include: #inc = #include; include });
                        Field::maybe_on_demand(block, &include, &ctor)
                    }
                    (_, None) => return err("missing `#[view(include = |arch| ...)]`"),
                }
            }
            FieldType::Listed(id, value) => {
                if include.is_some() {
                    return err("`include` isn't needed, as the list of registers can be empty");
                }
                let Some(regs) = regs.map(|closure| closure.eval()) else {
                    return err("missing `#[view(regs = |arch| ...)]`");
                };
                let kind = VariantKind::Listed(id.clone(), value.clone());
                let ctor = groups.push(name, &field.attrs, kind);
                Field::listed(id, value, &regs, &ctor)
            }
        });
    }

    // if no field references `arch`, make the impl generic over any arch
    let mut generics = item.generics.clone();
    let arch = arch.unwrap_or_else(|| {
        generics.params.push(syn::parse_quote!(__A: ?Sized));
        syn::parse_quote!(__A)
    });
    let (impl_generics, _, _) = generics.split_for_impl();
    let (_, ty_generics, where_clause) = item.generics.split_for_impl();
    let reg = &groups.reg;
    let (view_trait, check_order) = (typed("RegisterView"), typed("check_order"));
    let enums = groups.expand(&item, lifetime)?;
    let describe = fields.iter().map(|f| &f.describe);
    let add_size = fields.iter().map(|f| &f.add_size);
    let take = fields.iter().map(|f| &f.take);
    let find_size = fields.iter().map(|f| &f.find_size);
    let view = fields.iter().map(|f| &f.view);
    Ok(quote! {
        #enums

        #[allow(unused_variables, unused_assignments, unused_mut)]
        impl #impl_generics #view_trait<#lifetime, #arch> for #ident #ty_generics #where_clause {
            type Register = #reg #ty_generics;

            fn describe_registers(
                arch: &#arch,
                table: &mut ::gdbstub::arch::RegisterTable<'_>,
            ) {
                #(#describe)*
            }

            #[inline(always)]
            fn view_size(arch: &#arch) -> usize {
                let mut size = 0;
                #(#add_size)*
                size
            }

            fn view_registers(arch: &#arch, mut buf: &#lifetime mut [u8]) -> Option<Self> {
                const { #check_order(&[#(<#blocks as #block_trait>::NUMBERS),*]) }
                let view = #ident { #(#names: #take),* };
                // suppress dead_code on zero-sized placeholder fields
                #(let _ = &view.#placeholders;)*
                buf.is_empty().then_some(view)
            }

            fn register_size(arch: &#arch, num: u16) -> Option<usize> {
                #(#find_size)*
                None
            }

            fn view_register(
                arch: &#arch,
                num: u16,
                mut buf: &#lifetime mut [u8],
            ) -> Option<Self::Register> {
                #(#view)*
                None
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enums() {
        let out = expand(quote! {
            #[view(arch = Foo<W>)]
            struct FooRegisters<'a, W: Word> {
                core: &'a mut foo::FooCore<W>,
                /// Only if there's an FPU.
                #[view(include = |_| false)]
                float: Option<&'a mut Bar>,
                #[view(include = |arch| arch.vector)]
                vector: typed::MaybeOnDemand<&'a mut Vector<W>>,
                r#virtual: OnDemandBlock<FooTimer>,
                #[view(regs = |arch| arch.csrs)]
                csr: typed::OnDemandById<CsrId, W>,
            }
        });
        let out = out.unwrap().to_string();
        let expected = quote! {
            enum FooRegister<'a, W: Word> {
                Core(foo::FooCoreRegister<'a, W>),
                #[doc = r" Only if there's an FPU."]
                Float(BarRegister<'a>),
                Vector(VectorRegister<'a, W>),
                Virtual(FooTimerRegister<'a>),
                Csr(CsrId, &'a mut W),
            }
        };
        assert!(out.contains(&expected.to_string()), "{out}");
    }

    #[test]
    fn single_group() {
        let out = expand(quote! {
            struct FooRegisters<'a, W: Word> { core: &'a mut Core<W> }
        });
        let out = out.unwrap().to_string();
        let reg = quote!(
            type FooRegister<'a, W> = CoreRegister<'a, W>;
        )
        .to_string();
        assert!(out.contains(&reg), "{out}");
    }

    #[test]
    fn mistakes() {
        #[track_caller]
        fn check(item: TokenStream, expected: &str) {
            let e = expand(item).unwrap_err().to_string();
            assert!(e.contains(expected), "{e}");
        }
        check(
            quote!(
                struct Foo<'a> {
                    core: &'a mut Core,
                }
            ),
            "has to be named `...Registers`",
        );
        let field = |field: TokenStream, expected| {
            let item = quote! {
                #[view(arch = Foo)]
                struct FooRegisters<'a> { core: &'a mut Core, #field }
            };
            check(item, expected);
        };
        field(quote!(a: &'a A), "expected `&'a mut T`");
        field(quote!(a: Option<A>), "expected `&'a mut T`");
        field(quote!(a: Option<&'a mut A>), "missing `#[view(include");
        field(
            quote!(#[view(include = |_| true)] a: &'a mut A),
            "has to be an `Option`",
        );
        field(quote!(a: MaybeOnDemand<A>), "expected `&'a mut T`");
        field(quote!(a: MaybeOnDemand<&'a A>), "expected `&'a mut T`");
        field(
            quote!(a: MaybeOnDemand<&'a mut A>),
            "missing `#[view(include",
        );
        field(quote!(a: OnDemandBlock<Id, u32_le>), "expected `&'a mut T`");
        field(quote!(a: OnDemandById<Id, u32_le>), "missing `#[view(regs");
        field(
            quote!(#[view(include = |_| true)] a: OnDemandById<Id, u32_le>),
            "`include` isn't needed",
        );
        field(
            quote!(#[view(regs = |_| &[])] a: OnDemandBlock<A>),
            "`regs` is only used for",
        );
        field(
            quote!(#[view(regs = |_| &[])] a: MaybeOnDemand<&'a mut A>),
            "`regs` is only used for",
        );
        field(
            quote!(#[view(if = |_| true)] a: Option<&'a mut A>),
            "expected identifier",
        );
        field(
            quote!(#[view(include = true)] a: Option<&'a mut A>),
            "expected `|`",
        );
        check(
            quote! {
                struct FooRegisters<'a> {
                    #[view(include = |_| true)]
                    core: Option<&'a mut Core>,
                }
            },
            "add `#[view(arch = ...)]`",
        );
    }
}
