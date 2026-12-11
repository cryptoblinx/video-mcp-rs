//! Recipe files: they parse, every value they reference exists, and they agree with the code.

use serde_json::json;
use video_mcp_rs::qc;
use video_mcp_rs::recipe::{self, Action, BUILTIN, Fill};

fn fill() -> Fill<'static> {
    Fill {
        input: "in.mp4",
        name: "job",
        reference: Some("raw.mp4"),
    }
}

#[test]
fn every_builtin_recipe_parses_and_fills() {
    for (name, _) in BUILTIN {
        let r = recipe::builtin(name).unwrap();
        assert_eq!(r.name, name);
        for n in 1..=r.steps.len() {
            let a = r
                .action(n, &fill())
                .unwrap_or_else(|e| panic!("{name} step {n}: {e}"));
            if let Action::Call { args, .. } = a {
                let text = args.to_string();
                assert!(
                    !text.contains('{') || !text.contains("{input}"),
                    "{name} step {n} left a placeholder"
                );
                assert!(
                    !text.contains("\"$"),
                    "{name} step {n} left a $value: {text}"
                );
            }
        }
    }
}

#[test]
fn loudness_targets_follow_jose_rule() {
    // final masters -14, loose voices -16 before mixing
    let target = |name: &str| {
        let r = recipe::builtin(name).unwrap();
        (1..=r.steps.len())
            .find_map(|n| match r.action(n, &fill()).unwrap() {
                Action::Call { tool, args, .. } if tool == "master_export" => {
                    args["target_lufs"].as_f64()
                }
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(target("reel-final"), -14.0);
    assert_eq!(target("heygen-9x16"), -14.0);
    assert_eq!(target("voice-prep"), -16.0);
}

#[test]
fn recipe_safe_zones_match_spec_check() {
    for name in ["reel-final", "heygen-9x16"] {
        let r = recipe::builtin(name).unwrap();
        assert_eq!(
            r.values["safe_zone"],
            json!([qc::SAFE_ZONE_TOP, qc::SAFE_ZONE_BOTTOM]),
            "{name}"
        );
    }
}

#[test]
fn caption_block_sits_inside_the_safe_box() {
    let r = recipe::builtin("heygen-9x16").unwrap();
    let bottom = r.values["captions"]["block_bottom"].as_f64().unwrap();
    assert!(bottom > qc::SAFE_ZONE_TOP && bottom < qc::SAFE_ZONE_BOTTOM);
    assert_eq!(r.values["captions"]["animation"], "none");
}

#[test]
fn reviewing_recipes_stop_before_mastering() {
    for name in ["reel-final", "heygen-9x16"] {
        let r = recipe::builtin(name).unwrap();
        let kinds: Vec<String> = (1..=r.steps.len())
            .map(|n| match r.action(n, &fill()).unwrap() {
                Action::Stop(_) => "stop".into(),
                Action::Call { tool, .. } => tool,
            })
            .collect();
        let stop = kinds.iter().position(|k| k == "stop").unwrap();
        let master = kinds.iter().position(|k| k == "master_export").unwrap();
        assert!(stop < master, "{name}: {kinds:?}");
    }
}

#[test]
fn bad_recipes_are_refused() {
    let unknown = "name='x'\nsummary='s'\n[[steps]]\ntool='rm'\n";
    assert!(recipe::parse(unknown).unwrap_err().contains("unknown tool"));
    let both = "name='x'\nsummary='s'\n[[steps]]\ntool='probe'\nstop='hi'\n";
    assert!(recipe::parse(both).is_err());
    let nested = "name='x'\nsummary='s'\n[[steps]]\ntool='run_recipe'\n";
    assert!(recipe::parse(nested).is_err());
    let missing = "name='x'\nsummary='s'\n[[steps]]\ntool='loudness'\nargs={path='$nope'}\n";
    let r = recipe::parse(missing).unwrap();
    assert!(r.action(1, &fill()).unwrap_err().contains("$nope"));
    assert!(recipe::builtin("nope").is_err());
}

#[test]
fn run_names_are_plain() {
    assert!(recipe::check_name("reel-01_b").is_ok());
    for bad in ["", "../x", "a/b", "a b", "a%d", &"x".repeat(41)] {
        assert!(recipe::check_name(bad).is_err(), "{bad}");
    }
    assert_eq!(
        recipe::name_from_input("dir/My Reel (v2).mp4"),
        "My-Reel--v2-"
    );
}

#[test]
fn every_name_has_a_builtin() {
    use recipe::Name::*;
    for n in [ReelFinal, Heygen9x16, TakeQc, VoicePrep] {
        assert!(recipe::builtin(n.as_str()).is_ok(), "{}", n.as_str());
    }
    assert_eq!(BUILTIN.len(), 4);
}
