//! The arguments of an attribute: `name = "x", hidden, aliases = ["a"]`.

use proc_macro2::TokenStream;
use syn::parse::{Parse, ParseStream, Parser};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{Error, Expr, ExprLit, Ident, Lit, LitStr, Result, Token, parse_quote};

#[derive(Default)]
pub struct Args {
    /// Arguments without a name, which have to come first.
    pub positional: Vec<Expr>,
    pub named: Vec<(Ident, Expr)>,
}

enum Arg {
    Named(Ident, Expr),
    Positional(Expr),
}

impl Parse for Arg {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        if input.peek(Ident) && input.peek2(Token![=]) && !input.peek2(Token![==]) {
            let name = input.parse()?;
            input.parse::<Token![=]>()?;
            return Ok(Self::Named(name, input.parse()?));
        }
        Ok(Self::Positional(input.parse()?))
    }
}

impl Args {
    pub fn parse(tokens: TokenStream) -> Result<Self> {
        let mut args = Self { positional: Vec::new(), named: Vec::new() };
        for arg in Punctuated::<Arg, Token![,]>::parse_terminated.parse2(tokens)? {
            match arg {
                Arg::Named(name, value) => {
                    if args.named.iter().any(|(other, _)| *other == name) {
                        return Err(Error::new(name.span(), format!("`{name}` is given twice")));
                    }
                    args.named.push((name, value));
                }
                Arg::Positional(expr) => args.positional.push(expr),
            }
        }
        Ok(args)
    }

    /// Makes lone words that are in the list named arguments with the value `true`.
    pub fn name_flags(&mut self, flags: &[&str]) {
        let is_flag = |expr: &mut Expr| match expr {
            Expr::Path(path) => path.path.get_ident().is_some_and(|name| flags.iter().any(|f| name == f)),
            _ => false,
        };
        for flag in self.positional.extract_if(.., is_flag) {
            if let Expr::Path(path) = &flag
                && let Some(name) = path.path.get_ident()
            {
                self.named.push((name.clone(), parse_quote!(true)));
            }
        }
    }

    /// Rejects names that are not in the list.
    pub fn finish(&self, allowed: &[&str], attribute: &str) -> Result<()> {
        for (name, _) in &self.named {
            if !allowed.iter().any(|a| name == a) {
                let known = if allowed.is_empty() {
                    "it takes no arguments".to_owned()
                } else if let [only] = allowed {
                    format!("expected `{only}`")
                } else {
                    format!("expected one of `{}`", allowed.join("`, `"))
                };
                return Err(Error::new(
                    name.span(),
                    format!("`{attribute}` has no argument `{name}`; {known}"),
                ));
            }
        }
        if allowed.is_empty()
            && let Some(extra) = self.positional.first()
        {
            return Err(Error::new(extra.span(), format!("`{attribute}` takes no arguments")));
        }
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<&Expr> {
        self.named.iter().find(|(n, _)| n == name).map(|(_, value)| value)
    }

    pub fn string(&self, name: &str) -> Result<Option<LitStr>> {
        self.get(name).map(|expr| lit_str(expr, name)).transpose()
    }

    /// A string that can be given by name or as the first unnamed argument.
    pub fn string_or_positional(&self, name: &str) -> Result<Option<LitStr>> {
        match self.string(name)? {
            Some(value) => Ok(Some(value)),
            None => self.positional.first().map(|expr| lit_str(expr, name)).transpose(),
        }
    }
}

pub fn lit_str(expr: &Expr, name: &str) -> Result<LitStr> {
    match expr {
        Expr::Lit(ExprLit { lit: Lit::Str(value), .. }) => Ok(value.clone()),
        other => Err(Error::new(other.span(), format!("`{name}` must be a string literal"))),
    }
}
