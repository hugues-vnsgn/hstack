//! The parts of the Linux cage that stand alone.

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the cage that calls it is not here yet")
)]
mod door;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the cage that calls it is not here yet")
)]
mod filter;
