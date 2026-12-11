//! Recipes as data: one TOML file = house values + ordered steps + stops where a person decides.
//!
//! A step is either a tool call (`tool` + `args`) or a `stop` (text for the person).
//! In args, `"{input}"`, `"{name}"` and `"{reference}"` are filled from the call, and a string
//! `"$key"` is replaced by `values.key` from the same file, so each number lives in one place.
//! The recipes ship inside the binary (`recipes/*.toml`) and are public, exact values included.

use serde::Deserialize;
use serde_json::{Map, Value};

/// The recipes compiled into the binary: (name, TOML text).
pub const BUILTIN: [(&str, &str); 4] = [
    ("reel-final", include_str!("../recipes/reel-final.toml")),
    ("heygen-9x16", include_str!("../recipes/heygen-9x16.toml")),
    ("take-qc", include_str!("../recipes/take-qc.toml")),
    ("voice-prep", include_str!("../recipes/voice-prep.toml")),
];
/// Tools a recipe step may call (never `run_recipe` itself).
pub const STEP_TOOLS: [&str; 7] = [
    "probe",
    "cut",
    "concat",
    "spec_check",
    "loudness",
    "master_export",
    "contact_sheet",
];
pub const MAX_NAME_CHARS: usize = 40;

/// A built-in recipe, by name (listed as an enum in the tool schema).
#[derive(Debug, Clone, Copy, Deserialize, schemars::JsonSchema, PartialEq, Eq)]
pub enum Name {
    #[serde(rename = "reel-final")]
    ReelFinal,
    #[serde(rename = "heygen-9x16")]
    Heygen9x16,
    #[serde(rename = "take-qc")]
    TakeQc,
    #[serde(rename = "voice-prep")]
    VoicePrep,
}

impl Name {
    pub fn as_str(self) -> &'static str {
        match self {
            Name::ReelFinal => "reel-final",
            Name::Heygen9x16 => "heygen-9x16",
            Name::TakeQc => "take-qc",
            Name::VoicePrep => "voice-prep",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    pub name: String,
    pub summary: String,
    #[serde(default)]
    pub values: Map<String, Value>,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub tool: Option<String>,
    #[serde(default)]
    pub args: Map<String, Value>,
    /// Stop here and ask the person this.
    pub stop: Option<String>,
    /// End the run when this step's answer has `"verdict": "fail"`.
    #[serde(default)]
    pub halt_on_fail: bool,
}

/// What a step does once placeholders are filled.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Call {
        tool: String,
        args: Value,
        halt_on_fail: bool,
    },
    Stop(String),
}

pub fn parse(text: &str) -> Result<Recipe, String> {
    let r: Recipe =
        toml::from_str(text).map_err(|e| format!("recipe does not parse: {}", e.message()))?;
    if r.steps.is_empty() {
        return Err(format!("recipe {} has no steps", r.name));
    }
    for (i, s) in r.steps.iter().enumerate() {
        match (&s.tool, &s.stop) {
            (Some(t), None) if STEP_TOOLS.contains(&t.as_str()) => {}
            (None, Some(_)) => {}
            (Some(t), None) => return Err(format!("step {}: unknown tool {t}", i + 1)),
            _ => return Err(format!("step {}: needs exactly one of tool or stop", i + 1)),
        }
    }
    Ok(r)
}

pub fn builtin(name: &str) -> Result<Recipe, String> {
    let (_, text) = BUILTIN.iter().find(|(n, _)| *n == name).ok_or_else(|| {
        let names: Vec<&str> = BUILTIN.iter().map(|(n, _)| *n).collect();
        format!("unknown recipe; one of: {}", names.join(", "))
    })?;
    parse(text)
}

/// Run name used for the `out/{name}/` folder: letters, digits, `-` and `_` only.
pub fn check_name(name: &str) -> Result<(), String> {
    let ok = !name.is_empty()
        && name.chars().count() <= MAX_NAME_CHARS
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok {
        Ok(())
    } else {
        Err(format!(
            "name must be 1..={MAX_NAME_CHARS} of a-z A-Z 0-9 - _"
        ))
    }
}

/// A default run name from the input's file stem.
pub fn name_from_input(input: &str) -> String {
    let stem = std::path::Path::new(input)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let clean: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .take(MAX_NAME_CHARS)
        .collect();
    if clean.is_empty() {
        "run".into()
    } else {
        clean
    }
}

pub struct Fill<'a> {
    pub input: &'a str,
    pub name: &'a str,
    pub reference: Option<&'a str>,
}

impl Recipe {
    pub fn uses_reference(&self) -> bool {
        self.steps.iter().any(|s| {
            s.args
                .values()
                .any(|v| v.as_str().is_some_and(|t| t.contains("{reference}")))
        })
    }

    /// Step `n` (1-based) with every placeholder and `$value` filled.
    pub fn action(&self, n: usize, fill: &Fill<'_>) -> Result<Action, String> {
        let step = self.steps.get(n.wrapping_sub(1)).ok_or("no such step")?;
        if let Some(text) = &step.stop {
            return Ok(Action::Stop(fill_text(text, fill)?));
        }
        let mut args = Map::new();
        for (k, v) in &step.args {
            args.insert(k.clone(), self.fill_value(v, fill)?);
        }
        Ok(Action::Call {
            tool: step.tool.clone().unwrap_or_default(),
            args: Value::Object(args),
            halt_on_fail: step.halt_on_fail,
        })
    }

    fn fill_value(&self, v: &Value, fill: &Fill<'_>) -> Result<Value, String> {
        match v {
            Value::String(s) if s.starts_with('$') => self
                .values
                .get(&s[1..])
                .cloned()
                .ok_or_else(|| format!("recipe value {s} is not defined")),
            Value::String(s) => Ok(Value::String(fill_text(s, fill)?)),
            other => Ok(other.clone()),
        }
    }
}

fn fill_text(s: &str, fill: &Fill<'_>) -> Result<String, String> {
    let mut out = s
        .replace("{input}", fill.input)
        .replace("{name}", fill.name);
    if out.contains("{reference}") {
        out = out.replace(
            "{reference}",
            fill.reference.ok_or("this recipe needs reference")?,
        );
    }
    Ok(out)
}
