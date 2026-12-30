//! Every scenario. See `run` in the library for how they are chosen and compared.

mod agy_logins;
mod diff_gate;
mod history;
mod holdouts;
mod intake;
mod killed;
mod ledgers;
mod pipeline;
mod publishing;
mod refusals;
mod review;
mod steps;
mod steps_support;
mod stops;
mod verifier;
mod view;
mod views;

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("golden");
    // `status_of_a_working_run` waits the longest, so nothing should have to wait for it.
    let all: Vec<_> = [
        views::ALL,
        agy_logins::ALL,
        pipeline::ALL,
        diff_gate::ALL,
        verifier::ALL,
        stops::ALL,
        holdouts::ALL,
        publishing::ALL,
        killed::ALL,
        ledgers::ALL,
        refusals::ALL,
        intake::ALL,
        steps::ALL,
        review::ALL,
        history::ALL,
        view::ALL,
    ]
    .concat();
    factory_scenarios::run(&all, env!("CARGO_BIN_EXE_hstack-stand-in"), &golden)
}
