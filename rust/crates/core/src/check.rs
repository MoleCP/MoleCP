//! Self-test infrastructure shared by all crates: each crate exposes `self_test::run(&mut Checks)` with the cases
//! of its pure logic; `molecp-cli --self-test` prints them (one line per check, `ok    …` / `FAIL  …`) and a
//! cargo test per crate asserts that all pass. Checks touch no sockets, secret stores or user files.

use std::fmt::Write as _;

/// Collected results of named checks.
#[derive(Debug, Default)]
pub struct Checks {
    pub results: Vec<(String, bool)>,
}

impl Checks {
    pub fn expect(&mut self, condition: bool, name: &str) {
        self.results.push((name.to_owned(), condition));
    }

    pub fn failures(&self) -> Vec<&str> {
        self.results
            .iter()
            .filter(|(_, ok)| !ok)
            .map(|(n, _)| n.as_str())
            .collect()
    }

    /// One line per check (the format `tests/regression.sh` counts), plus the summary line.
    pub fn report(&self) -> String {
        let mut out = String::new();
        for (name, ok) in &self.results {
            out += if *ok { "ok    " } else { "FAIL  " };
            out += name;
            out += "\n";
        }
        let failed = self.failures().len();
        let _ = writeln!(out, "{} passed, {failed} failed", self.results.len() - failed);
        out
    }
}
