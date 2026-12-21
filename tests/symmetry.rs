//! ONE concept, ONE word, in Rust and in a workflow file: every key of a term and of an atom in the file's schema (`rlt
//! schema workflow`) is a constructor (`task(..)`), a builder method (`.writes(..)`) or a constructor's argument of the
//! same name in Rust, and every one of those is a key of the file. The Rust side is listed in one place,
//! `relentless::algebra::{HEADS, KEYS, ARGS, RUST_ONLY}`; the builder methods of the atoms' own keys are generated with
//! their names, the shared ones are called below so a name without its method does not compile.

use relentless::algebra::{ARGS, HEADS, KEYS, RUST_ONLY};
use relentless::prelude::*;
use std::collections::BTreeSet;

/// The keys of the term and the atoms in the workflow file's schema.
fn file_keys() -> BTreeSet<String> {
    let schema = relentless::workflow::term::schema();
    let defs = &schema["$defs"];
    let mut keys = BTreeSet::new();
    for def in ["NodeMap", "TaskAtom", "ScriptAtom", "GateAtom", "ConditionAtom", "ExamAtom", "SkipAtom"] {
        let props = defs[def]["properties"].as_object().unwrap_or_else(|| panic!("`{def}` in the schema"));
        keys.extend(props.keys().cloned());
    }
    keys
}

/// The words Rust has for them.
fn rust_keys() -> BTreeSet<String> {
    HEADS.iter().chain(KEYS.concat().iter()).chain(ARGS).map(|k| k.to_string()).collect()
}

#[test]
fn every_key_of_the_file_is_a_word_of_rust_and_back() {
    let (file, rust) = (file_keys(), rust_keys());
    let only_file: Vec<&String> = file.difference(&rust).collect();
    let only_rust: Vec<&String> = rust.difference(&file).collect();
    assert!(only_file.is_empty(), "keys of the file Rust has no word for: {only_file:?}");
    assert!(only_rust.is_empty(), "words of Rust the file has no key for: {only_rust:?}");
    // Rust's only words (RUST_ONLY): `choose`/`input` return a value a file has nowhere to put, and `into` makes a
    // direct-style function an atom (`Workflow::Direct`), which a file has no function to name
    for k in RUST_ONLY {
        assert!(!file.contains(*k), "`{k}` is listed as Rust's only, but the file has it");
    }
}

/// The shared builder methods exist under the names `KEYS` lists for them.
#[test]
fn the_shared_keys_are_methods() {
    let _ = |w: Workflow, inv: Invariant| {
        (w.clone().id("x").name("x").reads("x").before("x").after("x").meta(serde_yaml::Value::Null).max(1).until(evaluator("x")),
         when(evaluator("x"), w.clone()).otherwise(w.clone()), attempt(w.clone()).keep_if(evaluator("x")),
         import("m.e").with("k", "v").slots(Slots::default()), w.invariant(inv))
    };
    let _ = |w: Workflow, p: relentless::workflow::runner::format::Parallel| par([w]).lanes(p);
}
