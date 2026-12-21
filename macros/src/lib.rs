//! `#[relentless::main]`: `fn main() -> Workflow` (rlt runs the workflow it returns) or `fn main() -> Outcome` (direct
//! style) as a program's entry. `?` needs `main` to return a `Result`, and Rust's own exit for a `Result` is 1 for every
//! error; the attribute keeps the function as written (renamed) and adds the real `main`, which runs it (and the workflow
//! it returns) and exits with the run's code (`relentless::driver::current::main`). No dependencies: the function's
//! tokens are passed through, only its name is changed.

use proc_macro::{Ident, TokenStream, TokenTree};

/// The name the program's own `main` gets.
const BODY: &str = "__relentless_main";

/// Runs `fn main() -> Workflow` or `fn main() -> Outcome` on the project in the current directory and exits with the
/// run's code.
#[proc_macro_attribute]
pub fn main(_args: TokenStream, item: TokenStream) -> TokenStream {
    let mut after_fn = false;
    let renamed: TokenStream = item
        .into_iter()
        .map(|t| match t {
            TokenTree::Ident(i) if after_fn && i.to_string() == "main" => {
                after_fn = false;
                TokenTree::Ident(Ident::new(BODY, i.span()))
            }
            TokenTree::Ident(i) => {
                after_fn = i.to_string() == "fn";
                TokenTree::Ident(i)
            }
            other => other,
        })
        .collect();
    let entry: TokenStream = format!(
        "fn main() -> ::std::process::ExitCode {{ \
            ::relentless::driver::current::main(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/\", file!()), {BODY}) }}"
    )
    .parse()
    .expect("the entry parses");
    let mut out = renamed;
    out.extend(entry);
    out
}
