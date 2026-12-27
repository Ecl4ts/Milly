//! `#[derive(Union)]`, `#[derive(Literal)]` and `#[derive(FlagConverter)]`.

use proc_macro2::TokenStream;
use quote::{ToTokens, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{Attribute, Data, DeriveInput, Error, Expr, ExprLit, Fields, Lit, Meta, Result, Type};

use crate::args::{Args, lit_str};
use crate::func::doc_comment;

fn no_generics(input: &DeriveInput, what: &str) -> Result<()> {
    if input.generics.params.is_empty() {
        return Ok(());
    }
    Err(Error::new(input.generics.span(), format!("`{what}` cannot be derived for a type with parameters")))
}

fn variants<'a>(input: &'a DeriveInput, what: &str) -> Result<Vec<&'a syn::Variant>> {
    no_generics(input, what)?;
    match &input.data {
        Data::Enum(data) if !data.variants.is_empty() => Ok(data.variants.iter().collect()),
        _ => Err(Error::new(
            input.ident.span(),
            format!("`{what}` can only be derived for an enum with variants"),
        )),
    }
}

/// Reports a mistake once, without more errors about the missing trait.
pub fn derive(input: DeriveInput, expand: fn(DeriveInput) -> Result<TokenStream>) -> TokenStream {
    let name = input.ident.clone();
    let (generics, arguments, bounds) = input.generics.split_for_impl();
    let stub = quote! {
        impl #generics ::discord::commands::Converter for #name #arguments #bounds {
            async fn convert(_: &::discord::commands::Context, _: &str) -> ::discord::Result<Self> {
                ::core::unreachable!()
            }
        }
    };
    expand(input).unwrap_or_else(|error| {
        let error = error.to_compile_error();
        quote!(#error #stub)
    })
}

/// The hidden methods of a `Converter` that is also a `Transformer`, so that hybrid commands use the latter.
fn native() -> TokenStream {
    quote! {
        async fn from_option(
            __ctx: &::discord::commands::Context,
            __given: ::discord::__private::Given,
        ) -> ::discord::Result<Self> {
            ::discord::__private::native_option(__ctx, __given).await
        }
    }
}

/// `#[derive(commands::Union)]`, for prefix commands and where possible slash commands.
pub fn union(input: DeriveInput) -> Result<TokenStream> {
    let name = &input.ident;
    let name_text = name.to_string();
    let mut attempts = TokenStream::new();
    let mut types = Vec::new();
    for variant in variants(&input, "Union")? {
        let ident = &variant.ident;
        let ty = match &variant.fields {
            Fields::Unnamed(fields) if fields.unnamed.len() == 1 => &fields.unnamed[0].ty,
            _ => {
                return Err(Error::new(
                    variant.span(),
                    "each variant of a `Union` holds one type, like `Member(Member)`",
                ));
            }
        };
        attempts.extend(quote_spanned! {ty.span()=>
            match ::discord::commands::run_converters::<#ty>(__ctx, __argument).await {
                ::core::result::Result::Ok(__value) => return ::core::result::Result::Ok(Self::#ident(__value)),
                ::core::result::Result::Err(__error) => __errors.push(__error),
            }
        });
        types.push(ty);
    }
    let transformer = union_transformer(&input, true)?;
    let native = native();
    Ok(quote! {
        #transformer

        #[automatically_derived]
        impl ::discord::commands::Converter for #name {
            fn type_info() -> ::discord::commands::ParameterType {
                ::discord::commands::ParameterType::new(#name_text).native::<Self>()
            }

            #native

            async fn convert(
                __ctx: &::discord::commands::Context,
                __argument: &str,
            ) -> ::discord::Result<Self> {
                let mut __errors = ::std::vec::Vec::new();
                #attempts
                ::core::result::Result::Err(::discord::__private::bad_union::<Self>(
                    __ctx,
                    ::std::vec![#(<#types as ::discord::commands::Converter>::type_info().name),*],
                    __errors,
                ))
            }
        }
    })
}

/// `#[derive(app_commands::Union)]`.
pub fn app_union(input: DeriveInput) -> Result<TokenStream> {
    union_transformer(&input, false)
}

/// `may_fail`: whether types that do not work in slash commands are allowed, as long as the union is not used
/// in one.
fn union_transformer(input: &DeriveInput, may_fail: bool) -> Result<TokenStream> {
    let name = &input.ident;
    let (mut options, mut attempts) = (TokenStream::new(), TokenStream::new());
    for variant in variants(input, "Union")? {
        let ident = &variant.ident;
        let ty = match &variant.fields {
            Fields::Unnamed(fields) if fields.unnamed.len() == 1 => &fields.unnamed[0].ty,
            _ => {
                return Err(Error::new(
                    variant.span(),
                    "each variant of a `Union` holds one type, like `Member(Member)`",
                ));
            }
        };
        let probe = quote!(::discord::__private::Probe::<#ty>(::core::marker::PhantomData));
        if !may_fail {
            options.extend(
                quote_spanned!(ty.span()=> let _ = <#ty as ::discord::app_commands::SlashParameter>::info;),
            );
        }
        options.extend(quote!(__options.push(#probe.option());));
        attempts.extend(quote! {
            if let ::core::result::Result::Ok(__value) = #probe.transform(__interaction, __value.clone()).await {
                return ::core::result::Result::Ok(Self::#ident(__value));
            }
        });
    }
    Ok(quote! {
        #[automatically_derived]
        const _: () = {
            #[allow(unused_imports)]
            use ::discord::__private::NotSlash as _;

            fn __option() -> ::discord::Result<(::discord::AppCommandOptionType, ::std::vec::Vec<::discord::ChannelType>)> {
                let mut __options = ::discord::__private::UnionOptions::new();
                #options
                ::discord::__private::union_option(__options)
            }

            impl ::discord::app_commands::Transformer for #name {
                type Output = Self;

                fn type_() -> ::discord::AppCommandOptionType {
                    // `validate` reports the error.
                    __option().map_or(::discord::AppCommandOptionType::String, |__option| __option.0)
                }

                fn channel_types() -> ::std::vec::Vec<::discord::ChannelType> {
                    __option().map_or_else(|_| ::std::vec::Vec::new(), |__option| __option.1)
                }

                async fn transform(
                    __interaction: &::discord::Interaction,
                    __value: ::discord::app_commands::OptionValue,
                ) -> ::discord::Result<Self> {
                    #attempts
                    ::core::result::Result::Err(::discord::__private::mismatch::<Self>(&__value))
                }

                fn validate() -> ::discord::Result<()> {
                    __option().map(|_| ())
                }
            }
        };
    })
}

/// A `Transformer` for an enum whose variants are choices with these names and values.
fn choices_transformer(
    name: &syn::Ident,
    choices: &[(&syn::Ident, String, TokenStream)],
    has_bool: bool,
) -> TokenStream {
    let idents = choices.iter().map(|choice| choice.0);
    let names = choices.iter().map(|choice| &choice.1);
    let values = choices.iter().map(|choice| &choice.2);
    let index = 0..choices.len();
    quote! {
        #[automatically_derived]
        impl ::discord::app_commands::Transformer for #name {
            type Output = Self;

            fn type_() -> ::discord::AppCommandOptionType {
                ::discord::__private::choices_type::<Self>()
            }

            fn choices() -> ::std::vec::Vec<::discord::app_commands::Choice> {
                ::std::vec![#(::discord::app_commands::Choice::new(#names, #values)),*]
            }

            async fn transform(
                _: &::discord::Interaction,
                __value: ::discord::app_commands::OptionValue,
            ) -> ::discord::Result<Self> {
                ::core::result::Result::Ok(match ::discord::__private::choice_index::<Self>(&__value)? {
                    #(#index => Self::#idents,)*
                    _ => return ::core::result::Result::Err(::discord::__private::mismatch::<Self>(&__value)),
                })
            }

            fn validate() -> ::discord::Result<()> {
                ::discord::__private::check_choices::<Self>(#has_bool)
            }
        }
    }
}

/// `#[derive(app_commands::Enum)]`.
pub fn app_enum(input: DeriveInput) -> Result<TokenStream> {
    let variants = variants(&input, "Enum")?;
    if variants.len() < 2 {
        return Err(Error::new(input.ident.span(), "an `Enum` requires at least two values"));
    }
    let numbered = variants.iter().any(|variant| variant.discriminant.is_some());
    let mut choices = Vec::new();
    for variant in variants {
        if !matches!(variant.fields, Fields::Unit) {
            return Err(Error::new(variant.fields.span(), "the variants of an `Enum` cannot hold values"));
        }
        let (ident, name) = (&variant.ident, variant.ident.to_string());
        let value = if numbered { quote!(Self::#ident as i64) } else { quote!(#name) };
        choices.push((ident, name, value));
    }
    Ok(choices_transformer(&input.ident, &choices, false))
}

fn attr_args(attr: &Attribute, attribute: &str, flags: &[&str], allowed: &[&str]) -> Result<Args> {
    match &attr.meta {
        Meta::List(list) => {
            let mut args = Args::parse(list.tokens.clone())?;
            args.name_flags(flags);
            args.finish(allowed, attribute)?;
            match args.positional.first() {
                None => Ok(args),
                Some(extra) => {
                    Err(Error::new(extra.span(), format!("the arguments of `{attribute}` need names")))
                }
            }
        }
        other => Err(Error::new(other.span(), "expected arguments in parentheses")),
    }
}

/// `SomeName` as `some_name`.
fn snake_case(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_uppercase() && !out.is_empty() {
            out.push('_');
        }
        out.extend(c.to_lowercase());
    }
    out
}

pub fn literal(input: DeriveInput) -> Result<TokenStream> {
    let name = &input.ident;
    let mut attempts = TokenStream::new();
    // How help and how error messages show the values, like `"a"` and `repr("a")`.
    let (mut shown, mut reprs) = (Vec::new(), Vec::new());
    let (mut seen_int, mut seen_bool) = (false, false);
    let mut choices = Vec::new();
    for variant in variants(&input, "Literal")? {
        if !matches!(variant.fields, Fields::Unit) {
            return Err(Error::new(variant.fields.span(), "the variants of a `Literal` cannot hold values"));
        }
        let ident = &variant.ident;
        let value = match variant.attrs.iter().find(|attr| attr.path().is_ident("literal")) {
            Some(attr) => attr.parse_args::<Expr>()?,
            None => {
                let text = snake_case(&ident.to_string());
                syn::parse_quote!(#text)
            }
        };
        let (ty, seen): (TokenStream, &mut bool) = match &value {
            Expr::Lit(ExprLit { lit: Lit::Str(text), .. }) => {
                let text = text.value();
                shown.push(format!("\"{text}\""));
                reprs.push(format!("'{text}'"));
                choices.push((ident, text.clone(), quote!(#text)));
                attempts.extend(quote! {
                    if __argument == #text {
                        return ::core::result::Result::Ok(Self::#ident);
                    }
                });
                continue;
            }
            Expr::Lit(ExprLit { lit: Lit::Bool(value), .. }) => {
                let text = if value.value { "True" } else { "False" };
                shown.push(text.to_owned());
                choices.push((ident, text.to_owned(), quote!(#text)));
                (quote!(bool), &mut seen_bool)
            }
            other => {
                let text = other.to_token_stream().to_string().replace(' ', "");
                if text.parse::<i64>().is_err() {
                    return Err(Error::new(
                        other.span(),
                        "a literal is a string, a whole number or a `bool`",
                    ));
                }
                choices.push((ident, text.clone(), quote!(#other)));
                shown.push(text);
                (quote!(i64), &mut seen_int)
            }
        };
        reprs.push(shown.last().cloned().unwrap_or_default());
        // One failed conversion is reported once for each type.
        let failed = if std::mem::replace(seen, true) { quote!({}) } else { quote!(__errors.push(__error)) };
        attempts.extend(quote! {
            match ::discord::commands::run_converters::<#ty>(__ctx, __argument).await {
                ::core::result::Result::Ok(#value) => return ::core::result::Result::Ok(Self::#ident),
                ::core::result::Result::Ok(_) => {}
                ::core::result::Result::Err(__error) => #failed,
            }
        });
    }
    let name_text = name.to_string();
    let transformer = choices_transformer(name, &choices, seen_bool);
    let native = native();
    Ok(quote! {
        #transformer

        #[automatically_derived]
        impl ::discord::commands::Converter for #name {
            #native

            async fn convert(
                __ctx: &::discord::commands::Context,
                __argument: &str,
            ) -> ::discord::Result<Self> {
                #[allow(unused_mut)]
                let mut __errors = ::std::vec::Vec::new();
                #attempts
                ::core::result::Result::Err(::discord::__private::bad_literal::<Self>(
                    __ctx,
                    &[#(#reprs),*],
                    __errors,
                    __argument,
                ))
            }

            fn type_info() -> ::discord::commands::ParameterType {
                let mut __type = ::discord::commands::ParameterType::new(#name_text).native::<Self>();
                __type.literals = ::std::vec![#(::std::string::String::from(#shown)),*];
                __type
            }
        }
    })
}

/// An integer or `None`-able option that is passed on as `Some(value)`.
fn optional(value: Option<&Expr>) -> TokenStream {
    match value {
        Some(value) => quote_spanned!(value.span()=> ::core::option::Option::Some(#value)),
        None => quote!(::core::option::Option::None),
    }
}

/// The closure that makes a default value.
pub fn default_value(expr: &Expr, ty: &Type) -> TokenStream {
    match expr {
        Expr::Closure(closure) => quote_spanned!(expr.span()=> #closure),
        Expr::Lit(ExprLit { lit: Lit::Str(text), .. }) => {
            quote_spanned!(expr.span()=> |_| -> #ty { ::core::convert::Into::into(#text) })
        }
        other => quote_spanned!(expr.span()=> |_| -> #ty { #other }),
    }
}

fn array(expr: &Expr) -> Result<Vec<syn::LitStr>> {
    match expr {
        Expr::Array(array) => array.elems.iter().map(|item| lit_str(item, "aliases")).collect(),
        other => Err(Error::new(other.span(), "`aliases` must be an array, like `[\"a\", \"b\"]`")),
    }
}

/// The same rules as `validate_flag_name` in discord.py.
fn check_name(name: &syn::LitStr, forbidden: &str) -> Result<()> {
    let text = name.value();
    let problem = if text.is_empty() {
        "flag names should not be empty".to_owned()
    } else if text.contains(char::is_whitespace) {
        format!("flag name '{text}' cannot have spaces")
    } else if text.contains('\\') {
        format!("flag name '{text}' cannot have backslashes")
    } else if text.contains(|c| forbidden.contains(c)) {
        format!("flag name '{text}' cannot have any of '{forbidden}' within them")
    } else {
        return Ok(());
    };
    Err(Error::new(name.span(), problem))
}

pub fn flag_converter(input: DeriveInput) -> Result<TokenStream> {
    no_generics(&input, "FlagConverter")?;
    let name = &input.ident;
    let name_text = name.to_string();
    let Data::Struct(syn::DataStruct { fields: Fields::Named(fields), .. }) = &input.data else {
        return Err(Error::new(
            name.span(),
            "`FlagConverter` can only be derived for a struct with named fields",
        ));
    };

    let mut options = Args::default();
    if let Some(attr) = input.attrs.iter().find(|attr| attr.path().is_ident("flags")) {
        let allowed = ["prefix", "delimiter", "case_insensitive"];
        options = attr_args(attr, "flags", &["case_insensitive"], &allowed)?;
    }
    let text = |key: &str, default: &str| -> Result<String> {
        Ok(options.string(key)?.map_or_else(|| default.to_owned(), |value| value.value()))
    };
    let (prefix, delimiter) = (text("prefix", "")?, text("delimiter", ":")?);
    let case_insensitive =
        options.get("case_insensitive").map_or_else(|| quote!(false), ToTokens::to_token_stream);
    let ignore_case = case_insensitive.to_string() == "true";
    let forbidden = format!("{delimiter}{prefix}");

    let (mut flags, mut values) = (Vec::new(), Vec::new());
    let mut taken: Vec<String> = Vec::new();
    let mut positional: Option<String> = None;
    for (index, field) in fields.named.iter().enumerate() {
        let Some(ident) = &field.ident else { continue };
        let ty = &field.ty;
        let attribute = syn::ext::IdentExt::unraw(ident).to_string();
        let mut args = Args::default();
        if let Some(attr) = field.attrs.iter().find(|attr| attr.path().is_ident("flag")) {
            let allowed =
                ["name", "aliases", "default", "max_args", "override_", "description", "positional"];
            args = attr_args(attr, "flag", &["override_", "positional"], &allowed)?;
        }
        let flag = args.string("name")?.unwrap_or_else(|| syn::LitStr::new(&attribute, ident.span()));
        let aliases = args.get("aliases").map(array).transpose()?.unwrap_or_default();
        let is_positional = match args.get("positional") {
            None => false,
            Some(Expr::Lit(ExprLit { lit: Lit::Bool(value), .. })) => value.value,
            Some(other) => return Err(Error::new(other.span(), "`positional` must be `true` or `false`")),
        };
        if is_positional && let Some(first) = positional.replace(flag.value()) {
            let message = format!("'{}' positional flag conflicts with '{first}' flag.", flag.value());
            return Err(Error::new(flag.span(), message));
        }
        for (position, candidate) in std::iter::once(&flag).chain(&aliases).enumerate() {
            check_name(candidate, &forbidden)?;
            let text = candidate.value();
            let key = if ignore_case { text.to_lowercase() } else { text.clone() };
            if taken.contains(&key) {
                let alias = if position == 0 { String::new() } else { format!(" alias '{text}'") };
                let message =
                    format!("'{}' flag{alias} conflicts with previous flag or alias.", flag.value());
                return Err(Error::new(candidate.span(), message));
            }
            taken.push(key);
        }

        let default = args.get("default").map(|expr| default_value(expr, ty));
        let has_default = default.is_some();
        let default = match default {
            Some(value) => quote!(::core::option::Option::Some(#value)),
            None => quote!(::core::option::Option::None),
        };
        let max_args = optional(args.get("max_args"));
        let override_ = optional(args.get("override_"));
        let description = match args.string("description")? {
            Some(text) => Some(text.value()),
            None => doc_comment(&field.attrs).map(|text| text.replace('\n', " ")),
        };
        let description = match description {
            Some(text) => quote!(::core::option::Option::Some(#text)),
            None => quote!(::core::option::Option::None),
        };
        flags.push(quote_spanned! {ty.span()=>
            ::discord::__private::Flag::new::<#ty>(#attribute, #flag, ::discord::__private::FlagOptions {
                aliases: &[#(#aliases),*],
                has_default: #has_default,
                max_args: #max_args,
                override_: #override_,
                description: #description,
                positional: #is_positional,
            })
        });
        values.push(quote_spanned! {ty.span()=>
            #ident: ::discord::__private::flag_value::<#ty>(__ctx, &__flags[#index], &mut __values, #default).await?
        });
    }

    Ok(quote! {
        #[automatically_derived]
        impl ::discord::commands::Converter for #name {
            async fn convert(
                __ctx: &::discord::commands::Context,
                __argument: &str,
            ) -> ::discord::Result<Self> {
                ::discord::__private::convert_flags::<Self>(__ctx, __argument).await
            }

            fn type_info() -> ::discord::commands::ParameterType {
                let mut __type = ::discord::commands::ParameterType::new(#name_text);
                __type.flags = ::core::option::Option::Some(
                    <Self as ::discord::commands::FlagConverter>::get_flags(),
                );
                __type
            }

            async fn from_option(
                __ctx: &::discord::commands::Context,
                __given: ::discord::__private::Given,
            ) -> ::discord::Result<Self> {
                ::discord::__private::flags_option::<Self>(__ctx, __given).await
            }

            async fn construct_default(
                __ctx: &::discord::commands::Context,
            ) -> ::core::option::Option<::discord::Result<Self>> {
                ::discord::__private::default_flags::<Self>(__ctx).await
            }
        }

        #[automatically_derived]
        impl ::discord::commands::FlagConverter for #name {
            const PREFIX: &'static str = #prefix;
            const DELIMITER: &'static str = #delimiter;
            const CASE_INSENSITIVE: bool = #case_insensitive;

            fn get_flags() -> &'static [::discord::commands::Flag] {
                static FLAGS: ::std::sync::OnceLock<::std::vec::Vec<::discord::commands::Flag>> =
                    ::std::sync::OnceLock::new();
                FLAGS.get_or_init(|| ::std::vec![#(#flags),*])
            }

            async fn from_flags(
                __ctx: &::discord::commands::Context,
                #[allow(unused_mut)]
                mut __values: ::std::collections::BTreeMap<::std::string::String, ::std::vec::Vec<::std::string::String>>,
            ) -> ::core::result::Result<Self, ::discord::commands::CommandError> {
                let __flags = <Self as ::discord::commands::FlagConverter>::get_flags();
                ::core::result::Result::Ok(Self { #(#values),* })
            }
        }
    })
}
