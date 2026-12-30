//! The two login files of `agy` and the marker that picks the new one, through the whole program.

use anyhow::Result;
use factory_scenarios::{Scenario, World};
use serde_json::json;

pub const ALL: &[Scenario] = &[
    Scenario {
        name: "agy_new_login_builds_and_reviews",
        play: new_login_builds_and_reviews,
    },
    Scenario {
        name: "agy_new_login_wins_over_the_old",
        play: new_login_wins_over_the_old,
    },
    Scenario {
        name: "agy_old_login_wins_without_the_marker",
        play: old_login_wins_without_the_marker,
    },
    Scenario {
        name: "agy_new_login_seen_by_doctor",
        play: new_login_seen_by_doctor,
    },
];

fn new_login_builds_and_reviews(world: &mut World) -> Result<()> {
    world.use_agy_only();
    world.set_agy_new(&json!({"attempts": {
        "builder-1": {"refresh_login": true},
        "verifier-1": {},
    }}))?;
    world.run_to("VERIFIED")?;
    world.note_agy_logins()?;
    Ok(())
}

fn new_login_wins_over_the_old(world: &mut World) -> Result<()> {
    world.use_agy_only();
    let fresh = json!({"attempts": {
        "builder-1": {"refresh_login": true},
        "verifier-1": {},
    }});
    world.set_agy_both_raw("", &fresh, true)?;
    world.run_to("VERIFIED")?;
    world.note_agy_logins()?;
    Ok(())
}

fn old_login_wins_without_the_marker(world: &mut World) -> Result<()> {
    world.use_agy_only();
    let old = json!({"attempts": {
        "builder-1": {"refresh_login": true},
        "verifier-1": {},
    }});
    let stale = json!({"attempts": {"builder-1": {"exit": 1, "stderr": "new login is stale\n"}}});
    world.set_agy_both(&old, &stale, false)?;
    world.run_to("VERIFIED")?;
    world.note_agy_logins()?;
    Ok(())
}

fn new_login_seen_by_doctor(world: &mut World) -> Result<()> {
    world.use_agy_only();
    world.write_config()?;
    world.set_agy_new(&json!({}))?;
    world.expect(0, &["doctor", "--repo", "widgets"])?;
    Ok(())
}
