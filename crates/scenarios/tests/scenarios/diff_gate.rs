//! Each rule of the Diff Gate.

use anyhow::Result;
use factory_scenarios::{Scenario, Spec, World};
use serde_json::json;

pub const ALL: &[Scenario] = &[
    Scenario {
        name: "diff_gate_protected_files",
        play: protected_files,
    },
    Scenario {
        name: "diff_gate_package_json",
        play: package_json,
    },
    Scenario {
        name: "diff_gate_allowed_changes",
        play: allowed_changes,
    },
];

fn blocked(world: &mut World, edits: serde_json::Value) -> Result<()> {
    world.claude(json!({"builder-1": {"edits": edits}}))?;
    world.run_to("BLOCKED_DIFF_GATE")?;
    Ok(())
}

fn protected_files(world: &mut World) -> Result<()> {
    blocked(
        world,
        json!({"package-lock.json": "{\"lockfileVersion\": 9}\n"}),
    )?;
    blocked(
        world,
        json!({"config/new.yml": "level: 2\n", "src/app.txt": "hello world\n"}),
    )?;
    blocked(world, json!({"tests/existing.test.txt": "weaker\n"}))?;
    // Git sees a renamed file, and the old name is protected.
    blocked(
        world,
        json!({"tests/existing.test.txt": null, "src/moved.txt": "existing\n"}),
    )?;
    Ok(())
}

fn package_json(world: &mut World) -> Result<()> {
    let scripts = "{\"name\": \"widgets\", \"scripts\": {\"test\": \"true\"}}\n";
    blocked(world, json!({"package.json": scripts}))?;
    blocked(world, json!({"package.json": "{\"name\": \"widgets\", "}))?;
    let twice = "{\"name\": \"a\", \"name\": \"b\", \"scripts\": {\"test\": \"widget check\"}}\n";
    blocked(world, json!({"package.json": twice}))?;
    Ok(())
}

fn allowed_changes(world: &mut World) -> Result<()> {
    let edits = json!({
        "src/app.txt": "hello world\n",
        "tests/new.test.txt": "new\n",
        "tests/existing.test.txt": "changed\n",
        "config/settings.yml": "level: 2\n",
        "package.json": "{\"name\": \"widgets\", \"scripts\": {\"test\": \"widget check\"}, \
                         \"version\": \"2.0.0\"}\n",
    });
    world.claude(json!({"builder-1": {"edits": edits}}))?;
    let paths = "allowed_protected_paths: [config/settings.yml, 'tests/existing.test.txt']";
    world.run_spec_to(&Spec::with(paths), "VERIFIED")?;
    Ok(())
}
