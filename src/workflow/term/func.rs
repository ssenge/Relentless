//! An opaque Rust function as an atom of a term: a name, a [`Contract`] and a closure over the facade. Only the Rust
//! interpreter ([`crate::driver::Relentless::run_workflow`]) runs one; a workflow file cannot name it.

use std::sync::Arc;

use super::atoms::Contract;
use crate::driver::{Fatal, Relentless};

/// The closure of a [`Func`]: it does its work on the facade and says whether it did (`Ok(false)`: not met).
pub type FuncBody = dyn Fn(&Relentless) -> Result<bool, Fatal> + Send + Sync;

/// A Rust function as an atom: its precondition is checked before it runs, its postcondition after.
#[derive(Clone)]
pub struct Func {
    pub name: String,
    pub contract: Contract,
    pub body: Arc<FuncBody>,
}

impl Func {
    /// The function `body` named `name`, with an empty contract.
    pub fn new(name: impl Into<String>, body: impl Fn(&Relentless) -> Result<bool, Fatal> + Send + Sync + 'static) -> Func {
        Func { name: name.into(), contract: Contract::default(), body: Arc::new(body) }
    }

    /// This function with `contract`.
    pub fn contract(mut self, contract: Contract) -> Func {
        self.contract = contract;
        self
    }
}

/// A closure has no `Debug`: the name and the contract stand for it.
impl std::fmt::Debug for Func {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Func").field("name", &self.name).field("contract", &self.contract).finish_non_exhaustive()
    }
}
