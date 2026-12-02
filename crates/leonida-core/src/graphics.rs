//! Graphics profiles and user overrides, resolved before the GPU reads its switches.
//!
//! Resolution is pure: callers provide the adapter and environment, then apply the
//! returned plan at startup. This module never changes the process environment.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};

const CATALOG: &str = include_str!("../../../gpu-profiles.json");

pub type Environment = BTreeMap<String, String>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Adapter {
    pub name: String,
    pub vendor: String,
    pub vram_mb: u64,
}

impl Adapter {
    /// DXVK can hide NVIDIA's PCI ID behind AMD's while preserving the adapter name.
    /// Keep profile matching on the named hardware in that specific case.
    pub fn from_dxgi(name: String, vendor_id: u32, vram_mb: u64) -> Self {
        let vendor = match vendor_id {
            0x1002 if name.to_ascii_lowercase().starts_with("nvidia ") => "nvidia",
            0x10de => "nvidia",
            0x1002 => "amd",
            0x8086 => "intel",
            _ => "other",
        };
        Self { name, vendor: vendor.into(), vram_mb }
    }
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphicsSettings {
    /// Omitted: match the adapter. Empty or containing `none`: apply no profiles.
    pub profiles: Option<Vec<String>>,
    pub async_submit: Option<bool>,
    pub indirect_window: Option<bool>,
    pub join_parts: Option<bool>,
    pub card_rehash_runs: Option<bool>,
    pub card_windows_mb: Option<u64>,
    pub texture_room_percent: Option<u8>,
    pub texture_stage_mb: Option<u64>,
    // Nothing has read these keys' switches since the renderer swap (#128).
    // Older files still load: any value is taken and ignored (`retired`).
    async_present: Option<IgnoredAny>,
    queue2: Option<IgnoredAny>,
    copy_plain: Option<IgnoredAny>,
    back_own_view: Option<IgnoredAny>,
    indirect_gather: Option<IgnoredAny>,
    window_upload: Option<IgnoredAny>,
}

impl GraphicsSettings {
    /// The keys of this section that are read and ignored and were given.
    pub fn retired(&self) -> Vec<&'static str> {
        [
            ("async_present", self.async_present.is_some()),
            ("queue2", self.queue2.is_some()),
            ("copy_plain", self.copy_plain.is_some()),
            ("back_own_view", self.back_own_view.is_some()),
            ("indirect_gather", self.indirect_gather.is_some()),
            ("window_upload", self.window_upload.is_some()),
        ]
        .into_iter()
        .filter_map(|(key, given)| given.then_some(key))
        .collect()
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.card_windows_mb.is_none_or(|n| n <= u64::MAX >> 20),
            "[graphics].card_windows_mb is too large to convert to bytes"
        );
        ensure!(
            self.texture_room_percent
                .is_none_or(|n| (50..=97).contains(&n)),
            "[graphics].texture_room_percent must be between 50 and 97"
        );
        ensure!(
            self.texture_stage_mb.is_none_or(|n| (64..=4096).contains(&n)),
            "[graphics].texture_stage_mb must be between 64 and 4096"
        );
        if let Some(names) = &self.profiles {
            ensure!(
                names.iter().all(|name| !name.trim().is_empty()),
                "[graphics].profiles contains an empty name; use [] to disable profiles"
            );
        }
        Ok(())
    }

    fn values(&self) -> Environment {
        let mut values = Environment::new();
        for (name, value) in [
            ("ASYNC_SUBMIT", self.async_submit),
            ("INDIRECT_WINDOW", self.indirect_window),
            ("JOIN_PARTS", self.join_parts),
            ("CARD_REHASH_RUNS", self.card_rehash_runs),
        ] {
            if let Some(value) = value {
                values.insert(format!("LEONIDA_{name}"), u8::from(value).to_string());
            }
        }
        for (name, value) in [
            ("CARD_WINDOWS_MB", self.card_windows_mb),
            (
                "TEXTURE_ROOM_PERCENT",
                self.texture_room_percent.map(u64::from),
            ),
            ("TEXTURE_STAGE_MB", self.texture_stage_mb),
        ] {
            if let Some(value) = value {
                values.insert(format!("LEONIDA_{name}"), value.to_string());
            }
        }
        values
    }
}

/// Effective switches and their origins. Missing switches retain their code defaults.
#[derive(Debug, Clone, Serialize)]
pub struct Plan {
    pub gpu: Option<Adapter>,
    pub profiles: Vec<String>,
    pub settings: Environment,
    pub sources: BTreeMap<String, String>,
}

impl Plan {
    pub fn to_json(&self) -> Result<String> {
        serde_json::to_string_pretty(self).context("serializing graphics settings")
    }

    /// The settings a start puts into its own environment: all but those
    /// set there by hand, which have their value already.
    pub fn to_apply(&self) -> impl Iterator<Item = (&String, &String)> {
        self.settings
            .iter()
            .filter(|(name, _)| self.sources.get(*name).is_none_or(|s| s != "environment"))
    }
}

/// What [`note_applied`] noted.
static APPLIED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Notes the variables this start put into its environment from `plan`
/// ([`Plan::to_apply`]). A process it starts again (the title relaunching
/// itself) must not inherit them: it would take them for variables set by
/// hand, which beat the settings file, and keep this start's values over what
/// the F1 menu saved since.
pub fn note_applied(plan: &Plan) {
    let mut applied = APPLIED.lock().unwrap_or_else(|e| e.into_inner());
    applied.extend(plan.to_apply().map(|(name, _)| name.clone()));
}

/// The variables [`note_applied`] noted.
pub fn applied() -> Vec<String> {
    APPLIED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Leaves what [`note_applied`] noted out of the environment `command` passes
/// on: the process it starts works its plan out again, reading what the F1
/// menu saved since.
pub fn leave_out_applied(command: &mut std::process::Command) {
    for name in applied() {
        command.env_remove(name);
    }
}

/// Runtime switches profiles may supply. Paths, selection and early initialization
/// remain under the caller's control; probing an adapter must not change them.
pub fn is_setting_key(name: &str) -> bool {
    name.starts_with("LEONIDA_")
        && name.len() > "LEONIDA_".len()
        && name
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        && !name.starts_with("LEONIDA_RENDERDOC")
        && !matches!(
            name,
            "LEONIDA_CONFIG"
                | "LEONIDA_GAME_DIR"
                | "LEONIDA_CACHE_DIR"
                | "LEONIDA_DATA_DIR"
                | "LEONIDA_TEST_TITLES"
                | "LEONIDA_LOG"
                | "LEONIDA_PROFILE"
                | "LEONIDA_KEEP_WINDOW"
                | "LEONIDA_GRAPHICS_OFF"
                | "LEONIDA_SAVED_SETTINGS"
                | "LEONIDA_D3D12_WARP"
                | "LEONIDA_RELAUNCHED_FROM"
                | "LEONIDA_AUDIO_CAPTURE_OF"
        )
}

/// Windows environment keys are case-insensitive. Empty values are explicit too.
/// Refuse non-Unicode switch values instead of replacing them with a profile default.
pub fn snapshot_environment() -> Result<Environment> {
    snapshot_from(std::env::vars_os())
}

fn snapshot_from(
    vars: impl IntoIterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
) -> Result<Environment> {
    let mut snapshot = Environment::new();
    for (key, value) in vars {
        let name = key.to_string_lossy().to_ascii_uppercase();
        if !name.starts_with("LEONIDA_") {
            continue;
        }
        ensure!(
            key.to_str().is_some(),
            "a LEONIDA_ variable name is not valid Unicode; unset it"
        );
        if is_setting_key(&name)
            || matches!(
                name.as_str(),
                "LEONIDA_PROFILE" | "LEONIDA_GRAPHICS_OFF" | "LEONIDA_SAVED_SETTINGS"
            )
        {
            let value = value.into_string().map_err(|_| {
                anyhow::anyhow!("{name} is not valid Unicode; unset it or set a text value")
            })?;
            snapshot.insert(name, value);
        }
    }
    Ok(snapshot)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalog {
    #[serde(default, rename = "about")]
    _about: Vec<String>,
    profiles: Vec<Profile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    name: String,
    #[serde(default, rename = "measured")]
    _measured: Option<String>,
    #[serde(default)]
    opt_in: bool,
    /// Named groups select this profile only when its adapter matcher fits.
    #[serde(default)]
    presets: Vec<String>,
    #[serde(default, rename = "match")]
    matcher: Matcher,
    env: BTreeMap<String, Option<String>>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Matcher {
    vendor: Option<String>,
    min_vram_mb: Option<u64>,
    max_vram_mb: Option<u64>,
    name: Option<String>,
}

enum Selection {
    Auto,
    None,
    Named(BTreeSet<String>),
}

fn selection(settings: &GraphicsSettings, env: &Environment) -> Selection {
    let forced = env
        .get("LEONIDA_PROFILE")
        // This spelling already enables the diagnostics CPU sampling profiler.
        // Leave it for that consumer; graphics still use TOML or automatic matching.
        .filter(|value| !value.trim().is_empty() && value.as_str() != "1");
    let names = forced
        .map(|value| value.split(',').map(str::to_owned).collect::<Vec<_>>())
        .or_else(|| settings.profiles.clone());
    match names {
        None => Selection::Auto,
        Some(names) => {
            let names: BTreeSet<_> = names
                .iter()
                .map(|name| name.trim().to_lowercase())
                .filter(|name| !name.is_empty())
                .collect();
            if names.contains("none") || (names.is_empty() && forced.is_none()) {
                Selection::None
            } else if names.is_empty() {
                Selection::Auto
            } else {
                Selection::Named(names)
            }
        }
    }
}

fn normalized(env: &Environment) -> Environment {
    env.iter()
        .map(|(name, value)| (name.to_ascii_uppercase(), value.clone()))
        .collect()
}

/// Reads only the optional local catalog, next to the selected configuration file.
/// `none` and `LEONIDA_GRAPHICS_OFF=1` also work when that catalog is broken.
pub fn load(
    settings: &GraphicsSettings,
    source: Option<&Path>,
    gpu: Option<Adapter>,
    env: &Environment,
) -> Result<Plan> {
    for key in settings.retired() {
        eprintln!("[graphics].{key} does nothing any more and is ignored; it can be removed");
    }
    let env = normalized(env);
    let disabled = env
        .get("LEONIDA_GRAPHICS_OFF")
        .is_some_and(|value| value == "1")
        || matches!(selection(settings, &env), Selection::None);
    let local = if disabled {
        None
    } else {
        let parent = source.and_then(Path::parent).unwrap_or(Path::new("."));
        let path = parent.join("gpu-profiles.local.json");
        match std::fs::read_to_string(&path) {
            Ok(text) => Some(text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(error).with_context(|| format!("reading {}", path.display())),
        }
    };
    // The shared settings file (`crate::settings`): what the player chose in
    // the F1 menu or the launcher. Damaged or unreadable: left out, said why.
    let saved = if crate::settings::wanted(&env) {
        let loaded = crate::settings::load();
        for note in &loaded.notes {
            eprintln!("settings file: {note}");
        }
        loaded.switches
    } else {
        Environment::new()
    };
    resolve_with_saved(settings, gpu, &env, &saved, local.as_deref())
}

/// Environment overrides TOML, which overrides profiles in catalog order.
/// A null profile value cancels an earlier profile value, never a user override.
pub fn resolve(
    settings: &GraphicsSettings,
    gpu: Option<Adapter>,
    env: &Environment,
    local_json: Option<&str>,
) -> Result<Plan> {
    resolve_with_saved(settings, gpu, env, &Environment::new(), local_json)
}

/// [`resolve`], with the settings file's switches (`saved`) between the
/// environment and TOML: an environment variable set by hand, then the file,
/// then TOML, then the profiles. Only listed switches
/// (`crate::switches::SWITCHES`) are taken from `saved`.
pub fn resolve_with_saved(
    settings: &GraphicsSettings,
    gpu: Option<Adapter>,
    env: &Environment,
    saved: &Environment,
    local_json: Option<&str>,
) -> Result<Plan> {
    settings.validate()?;
    let env = normalized(env);
    let mut plan = Plan {
        gpu,
        profiles: Vec::new(),
        settings: Environment::new(),
        sources: BTreeMap::new(),
    };
    if !env
        .get("LEONIDA_GRAPHICS_OFF")
        .is_some_and(|value| value == "1")
    {
        let selected = selection(settings, &env);
        if !matches!(selected, Selection::None) {
            let mut profiles = parse_catalog(CATALOG, "built-in gpu-profiles.json")?;
            if let Some(local) = local_json {
                profiles.extend(parse_catalog(local, "gpu-profiles.local.json")?);
            }
            if let Selection::Named(names) = &selected {
                for name in names {
                    ensure!(
                        profiles
                            .iter()
                            .any(|profile| {
                                profile.name.eq_ignore_ascii_case(name)
                                    || profile.presets.iter()
                                        .any(|preset| preset.eq_ignore_ascii_case(name))
                            }),
                        "unknown graphics profile {name:?}; check [graphics].profiles or LEONIDA_PROFILE"
                    );
                }
            }
            for profile in profiles {
                let wanted = match &selected {
                    Selection::Auto => {
                        !profile.opt_in && profile.matcher.matches(plan.gpu.as_ref())?
                    }
                    Selection::Named(names) => {
                        profile.name.eq_ignore_ascii_case("base")
                            || names.contains(&profile.name.to_lowercase())
                            || (profile.presets.iter().any(|preset| {
                                names.contains(&preset.to_lowercase())
                            }) && profile.matcher.matches(plan.gpu.as_ref())?)
                    }
                    Selection::None => false,
                };
                if !wanted {
                    continue;
                }
                for (name, value) in profile.env {
                    if let Some(value) = value {
                        plan.settings.insert(name.clone(), value);
                        plan.sources
                            .insert(name, format!("profile:{}", profile.name));
                    } else {
                        plan.settings.remove(&name);
                        plan.sources.remove(&name);
                    }
                }
                plan.profiles.push(profile.name);
            }
        }
        for (name, value) in settings.values() {
            plan.settings.insert(name.clone(), value);
            plan.sources.insert(name, "config".into());
        }
        for (name, value) in normalized(saved) {
            // An empty value is the AUTO choice: what TOML, the profiles or
            // the code choose. Only a variable set by hand empties a switch.
            if value.trim().is_empty() {
                continue;
            }
            if is_setting_key(&name) && crate::switches::find(&name).is_some() {
                ensure!(!value.contains('\0'), "{name} contains a NUL character");
                plan.settings.insert(name.clone(), value);
                plan.sources.insert(name, "settings".into());
            }
        }
    }
    for (name, value) in env {
        if is_setting_key(&name) {
            ensure!(!value.contains('\0'), "{name} contains a NUL character");
            plan.settings.insert(name.clone(), value);
            plan.sources.insert(name, "environment".into());
        }
    }
    Ok(plan)
}

fn parse_catalog(text: &str, source: &str) -> Result<Vec<Profile>> {
    let catalog: Catalog =
        serde_json::from_str(text).with_context(|| format!("parsing {source}"))?;
    for profile in &catalog.profiles {
        ensure!(
            !profile.name.trim().is_empty() && profile.name.trim() == profile.name,
            "{source}: profile names must be nonempty without surrounding whitespace"
        );
        for preset in &profile.presets {
            ensure!(
                !preset.is_empty()
                    && preset.trim() == preset
                    && !matches!(preset.to_ascii_lowercase().as_str(), "base" | "none" | "1"),
                "{source}: profile {:?} has an invalid or reserved preset name {preset:?}",
                profile.name
            );
        }
        for (name, value) in &profile.env {
            ensure!(
                is_setting_key(name),
                "{source}: profile {:?} cannot set {name}",
                profile.name
            );
            ensure!(
                value.as_ref().is_none_or(|value| !value.contains('\0')),
                "{source}: {name} contains a NUL character"
            );
        }
        let matcher = &profile.matcher;
        if let Some(vendor) = &matcher.vendor {
            ensure!(
                matches!(
                    vendor.to_ascii_lowercase().as_str(),
                    "nvidia" | "amd" | "intel" | "other"
                ),
                "{source}: profile {:?} has unknown vendor {vendor:?}",
                profile.name
            );
        }
        if let (Some(min), Some(max)) = (matcher.min_vram_mb, matcher.max_vram_mb) {
            ensure!(
                min <= max,
                "{source}: profile {:?} has reversed VRAM limits",
                profile.name
            );
        }
        if let Some(pattern) = &matcher.name {
            pattern_tokens(pattern)
                .with_context(|| format!("{source}: profile {:?}", profile.name))?;
        }
    }
    Ok(catalog.profiles)
}

impl Matcher {
    fn matches(&self, gpu: Option<&Adapter>) -> Result<bool> {
        let Some(gpu) = gpu else {
            return Ok(self.vendor.is_none()
                && self.min_vram_mb.is_none()
                && self.max_vram_mb.is_none()
                && self.name.is_none());
        };
        if self
            .vendor
            .as_ref()
            .is_some_and(|vendor| !vendor.eq_ignore_ascii_case(&gpu.vendor))
            || self.min_vram_mb.is_some_and(|min| gpu.vram_mb < min)
            || self.max_vram_mb.is_some_and(|max| gpu.vram_mb > max)
        {
            return Ok(false);
        }
        match &self.name {
            Some(pattern) => wildcard(pattern, &gpu.name),
            None => Ok(true),
        }
    }
}

enum Token {
    Star,
    Any,
    Literal(char),
    Class(Vec<(char, char)>),
}

/// Case-insensitive `*`, `?` and `[abc]` / `[a-z]`; malformed or unsupported
/// escapes are errors rather than silently matching a different adapter.
fn pattern_tokens(pattern: &str) -> Result<Vec<Token>> {
    let chars: Vec<_> = pattern.to_lowercase().chars().collect();
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        tokens.push(match chars[at] {
            '*' => Token::Star,
            '?' => Token::Any,
            '`' => bail!("GPU name patterns do not support backtick escapes"),
            '[' => {
                let start = at + 1;
                let end = chars[start..]
                    .iter()
                    .position(|&c| c == ']')
                    .map(|n| start + n)
                    .context("GPU name pattern has an unclosed '['")?;
                ensure!(start < end, "GPU name pattern has an empty character class");
                ensure!(
                    !matches!(chars[start], '!' | '^'),
                    "GPU name patterns do not support negated character classes"
                );
                let mut ranges = Vec::new();
                at = start;
                while at < end {
                    if at + 2 < end && chars[at + 1] == '-' {
                        ensure!(
                            chars[at] <= chars[at + 2],
                            "GPU name pattern has a reversed range"
                        );
                        ranges.push((chars[at], chars[at + 2]));
                        at += 3;
                    } else {
                        ranges.push((chars[at], chars[at]));
                        at += 1;
                    }
                }
                Token::Class(ranges)
            }
            literal => Token::Literal(literal),
        });
        at += 1;
    }
    Ok(tokens)
}

fn wildcard(pattern: &str, name: &str) -> Result<bool> {
    let name: Vec<_> = name.to_lowercase().chars().collect();
    let mut matched = vec![false; name.len() + 1];
    matched[0] = true;
    for token in pattern_tokens(pattern)? {
        if matches!(token, Token::Star) {
            for i in 1..matched.len() {
                matched[i] |= matched[i - 1];
            }
        } else {
            for i in (1..matched.len()).rev() {
                let fits = match &token {
                    Token::Any => true,
                    Token::Literal(c) => *c == name[i - 1],
                    Token::Class(ranges) => {
                        ranges.iter().any(|&(a, b)| (a..=b).contains(&name[i - 1]))
                    }
                    Token::Star => unreachable!(),
                };
                matched[i] = matched[i - 1] && fits;
            }
            matched[0] = false;
        }
    }
    Ok(matched[name.len()])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn env(values: &[(&str, &str)]) -> Environment {
        values
            .iter()
            .map(|&(key, value)| (key.into(), value.into()))
            .collect()
    }

    fn gpu() -> Option<Adapter> {
        Some(Adapter {
            name: "NVIDIA GeForce RTX 5090".into(),
            vendor: "nvidia".into(),
            vram_mb: 32768,
        })
    }

    fn local(profiles: serde_json::Value) -> String {
        json!({ "profiles": profiles }).to_string()
    }

    #[test]
    fn automatic_defaults_are_exactly_the_measured_base() {
        let expected = env(&[
            ("LEONIDA_ASYNC_SUBMIT", "1"),
            ("LEONIDA_INDIRECT_WINDOW", "1"),
            ("LEONIDA_JOIN_PARTS", "1"),
            ("LEONIDA_CARD_REHASH_RUNS", "1"),
        ]);
        for gpu in [gpu(), None] {
            let plan = resolve(&GraphicsSettings::default(), gpu, &env(&[]), None).unwrap();
            assert_eq!(plan.profiles, ["base"]);
            assert_eq!(plan.settings, expected);
            assert!(plan.sources.values().all(|source| source == "profile:base"));
        }
    }

    #[test]
    fn the_settings_file_comes_under_the_environment_and_over_toml_and_profiles() {
        let local = local(json!([
            { "name": "test-dlss", "opt_in": true, "env": { "LEONIDA_DLSS": "quality" } }
        ]));
        let settings = GraphicsSettings {
            profiles: Some(vec!["test-dlss".into()]),
            texture_room_percent: Some(70),
            ..Default::default()
        };
        let saved = env(&[
            ("LEONIDA_DLSS", "balanced"),
            ("LEONIDA_TEXTURE_ROOM_PERCENT", "86"),
            ("LEONIDA_KBM_GTA", "1"),
            ("LEONIDA_MOUSE_SENS", "2"),
            // Not a listed switch: never taken from the file.
            ("LEONIDA_CARD_WINDOWS_MB", "4096"),
        ]);
        let by_hand = env(&[("LEONIDA_MOUSE_SENS", "0.5")]);
        let plan =
            resolve_with_saved(&settings, gpu(), &by_hand, &saved, Some(&local)).unwrap();
        // Over the profile and over TOML.
        assert_eq!(plan.settings["LEONIDA_DLSS"], "balanced");
        assert_eq!(plan.sources["LEONIDA_DLSS"], "settings");
        assert_eq!(plan.settings["LEONIDA_TEXTURE_ROOM_PERCENT"], "86");
        assert_eq!(plan.settings["LEONIDA_KBM_GTA"], "1");
        // Under a variable set by hand.
        assert_eq!(plan.settings["LEONIDA_MOUSE_SENS"], "0.5");
        assert_eq!(plan.sources["LEONIDA_MOUSE_SENS"], "environment");
        assert!(!plan.settings.contains_key("LEONIDA_CARD_WINDOWS_MB"));
        // Without a file, the profile's value as before.
        let plain = resolve(&settings, gpu(), &by_hand, Some(&local)).unwrap();
        assert_eq!(plain.settings["LEONIDA_DLSS"], "quality");
        assert_eq!(plain.sources["LEONIDA_DLSS"], "profile:test-dlss");
        // Graphics off: the file is left out too.
        let off = env(&[("LEONIDA_GRAPHICS_OFF", "1")]);
        let plan = resolve_with_saved(&settings, gpu(), &off, &saved, Some(&local)).unwrap();
        assert!(!plan.settings.contains_key("LEONIDA_DLSS"));
    }

    #[test]
    fn a_relaunch_reads_what_the_menu_saved_since_the_start() {
        let settings = GraphicsSettings::default();
        let by_hand = env(&[("LEONIDA_KBM_GTA", "1")]);
        let at_start = env(&[("LEONIDA_MOUSE_SENS", "1.5")]);
        let plan = resolve_with_saved(&settings, gpu(), &by_hand, &at_start, None).unwrap();
        // The start's environment once the plan is applied.
        let mut started = by_hand.clone();
        started.extend(plan.to_apply().map(|(k, v)| (k.clone(), v.clone())));
        assert!(
            plan.to_apply().all(|(k, _)| k != "LEONIDA_KBM_GTA"),
            "set by hand"
        );
        assert_eq!(started["LEONIDA_MOUSE_SENS"], "1.5");
        note_applied(&plan);
        // The F1 menu saves another sensitivity, then the title relaunches.
        let saved = env(&[("LEONIDA_MOUSE_SENS", "2")]);
        // Inherited whole, the start's value would pass for one set by hand.
        let stale = resolve_with_saved(&settings, gpu(), &started, &saved, None).unwrap();
        assert_eq!(stale.settings["LEONIDA_MOUSE_SENS"], "1.5");
        // The relaunch's command, as `lifecycle::relaunch` builds it: without
        // what the start applied, the file's newer value wins and what was set
        // by hand stays.
        let mut command = std::process::Command::new("leonida");
        leave_out_applied(&mut command);
        let mut relaunched = started.clone();
        for (name, value) in command.get_envs() {
            let name = name.to_string_lossy().into_owned();
            match value {
                Some(value) => relaunched.insert(name, value.to_string_lossy().into_owned()),
                None => relaunched.remove(&name),
            };
        }
        assert!(!relaunched.contains_key("LEONIDA_MOUSE_SENS"));
        let plan = resolve_with_saved(&settings, gpu(), &relaunched, &saved, None).unwrap();
        assert_eq!(plan.settings["LEONIDA_MOUSE_SENS"], "2");
        assert_eq!(plan.sources["LEONIDA_MOUSE_SENS"], "settings");
        assert_eq!(plan.sources["LEONIDA_KBM_GTA"], "environment");
        assert_eq!(plan.sources["LEONIDA_ASYNC_SUBMIT"], "profile:base");
    }

    #[test]
    fn an_empty_value_in_the_settings_file_leaves_the_choice_to_the_rest() {
        let local = local(json!([
            { "name": "test-room", "opt_in": true,
              "env": { "LEONIDA_TEXTURE_ROOM_PERCENT": "80" } }
        ]));
        let settings = GraphicsSettings {
            profiles: Some(vec!["test-room".into()]),
            ..Default::default()
        };
        let saved = env(&[
            ("LEONIDA_TEXTURE_ROOM_PERCENT", ""),
            ("LEONIDA_TEXTURE_STAGE_MB", " "),
        ]);
        let plan = resolve_with_saved(&settings, gpu(), &env(&[]), &saved, Some(&local)).unwrap();
        assert_eq!(plan.settings["LEONIDA_TEXTURE_ROOM_PERCENT"], "80");
        assert_eq!(plan.sources["LEONIDA_TEXTURE_ROOM_PERCENT"], "profile:test-room");
        assert!(!plan.settings.contains_key("LEONIDA_TEXTURE_STAGE_MB"));
        // A variable set empty by hand still empties it.
        let by_hand = env(&[("LEONIDA_TEXTURE_ROOM_PERCENT", "")]);
        let plan = resolve_with_saved(&settings, gpu(), &by_hand, &saved, Some(&local)).unwrap();
        assert_eq!(plan.settings["LEONIDA_TEXTURE_ROOM_PERCENT"], "");
    }

    #[test]
    fn correctness_profiles_are_opt_in_and_respect_environment_overrides() {
        let (profile, key) = ("nvidia-code-tables", "LEONIDA_CODE_TABLE_CHUNKS");
        let automatic = resolve(&GraphicsSettings::default(), gpu(), &env(&[]), None).unwrap();
        assert!(!automatic.settings.contains_key(key));
        assert!(!automatic.profiles.iter().any(|name| name == profile));

        let settings = GraphicsSettings {
            profiles: Some(vec![profile.into()]),
            ..Default::default()
        };
        let selected = resolve(&settings, gpu(), &env(&[]), None).unwrap();
        assert_eq!(selected.profiles, ["base", profile]);
        assert_eq!(selected.settings[key], "1");
        assert_eq!(selected.sources[key], format!("profile:{profile}"));

        let overridden = resolve(&settings, gpu(), &env(&[(key, "0")]), None).unwrap();
        assert_eq!(overridden.settings[key], "0");
        assert_eq!(overridden.sources[key], "environment");

        let settings = GraphicsSettings {
            profiles: Some(vec!["readback-order".into()]),
            ..Default::default()
        };
        let selected = resolve(&settings, gpu(), &env(&[]), None).unwrap();
        assert!(!automatic.profiles.iter().any(|name| name == "readback-order"));
        assert_eq!(selected.profiles, ["base", "readback-order"]);
        assert_eq!(selected.settings, automatic.settings);
    }

    #[test]
    fn dxvk_hidden_nvidia_selects_the_same_proton_profiles() {
        let settings = GraphicsSettings {
            profiles: Some(vec!["proton".into()]),
            ..Default::default()
        };
        let hidden = Adapter::from_dxgi("NVIDIA GeForce RTX 5090".into(), 0x1002, 32768);
        let actual = resolve(&settings, Some(hidden), &env(&[]), None).unwrap();
        let expected = resolve(&settings, gpu(), &env(&[]), None).unwrap();
        assert_eq!(actual.profiles, expected.profiles);
        assert_eq!(actual.settings, expected.settings);
        for (name, id, vendor) in [
            ("AMD Radeon RX 7900", 0x1002, "amd"),
            ("AMD test NVIDIA", 0x1002, "amd"),
            ("Intel Arc", 0x8086, "intel"),
            ("NVIDIA test", 0xffff, "other"),
            ("GeForce", 0x10de, "nvidia"),
        ] {
            assert_eq!(Adapter::from_dxgi(name.into(), id, 8192).vendor, vendor);
        }
    }

    #[test]
    fn proton_uses_guarded_loads_without_the_stalled_compiler_workaround() {
        let settings = GraphicsSettings {
            profiles: Some(vec!["proton".into()]),
            ..Default::default()
        };
        let plan = resolve(&settings, gpu(), &env(&[]), None).unwrap();
        assert!(!plan.settings.contains_key("LEONIDA_PIPELINE_WAIT_CAP_MS"));
        assert!(!plan.profiles.iter().any(|name| name == "proton-pipeline-wait"));
        assert_eq!(plan.settings["LEONIDA_BUFFER_LOAD_GUARDS"], "1");
        assert_eq!(plan.sources["LEONIDA_BUFFER_LOAD_GUARDS"], "profile:proton-buffer-exec");
    }

    #[test]
    fn proton_preset_matches_all_individual_profiles_on_nvidia() {
        let settings = GraphicsSettings {
            profiles: Some(vec!["PrOtOn".into()]),
            ..Default::default()
        };
        let plan = resolve(&settings, gpu(), &env(&[]), None).unwrap();
        let individual = GraphicsSettings {
            profiles: Some(vec![
                "nvidia-code-tables".into(),
                "readback-order".into(),
                "nvidia-swap".into(),
                "proton-page-writes".into(),
                "proton-uint-images".into(),
                "proton-buffer-exec".into(),
                "proton-ambient-auto".into(),
            ]),
            ..Default::default()
        };
        let expected = resolve(&individual, gpu(), &env(&[]), None).unwrap();
        assert_eq!(plan.settings, expected.settings);
        assert_eq!(plan.profiles, expected.profiles);
        assert_eq!(plan.sources, expected.sources);
        assert!(!plan.settings.contains_key("LEONIDA_PIPELINE_WAIT_CAP_MS"));
        assert_eq!(plan.settings["LEONIDA_BUFFER_LOAD_GUARDS"], "1");
        assert_eq!(plan.settings["LEONIDA_PAGE_WINDOW_LOCK"], "1");
        assert_eq!(plan.settings["LEONIDA_UINT_IMAGES"], "1");
        assert_eq!(plan.settings["LEONIDA_AMBIENT_AUTO"], "1");
        assert_eq!(plan.sources["LEONIDA_AMBIENT_AUTO"], "profile:proton-ambient-auto");
        assert!(plan.profiles.iter().any(|name| name == "nvidia-swap"));
        let overrides = env(&[
            ("LEONIDA_PIPELINE_WAIT_CAP_MS", "0"),
            ("LEONIDA_PAGE_WINDOW_LOCK", "0"),
            ("LEONIDA_UINT_IMAGES", "0"),
            ("LEONIDA_CODE_TABLE_CHUNKS", "0"),
            ("LEONIDA_THIN", "0"),
            ("LEONIDA_AMBIENT_AUTO", "0"),
            ("LEONIDA_BUFFER_LOAD_GUARDS", "0"),
        ]);
        let disabled = resolve(&settings, gpu(), &overrides, None).unwrap();
        for key in overrides.keys() {
            assert_eq!(disabled.settings[key], "0");
            assert_eq!(disabled.sources[key], "environment");
        }
    }

    #[test]
    fn proton_preset_gates_nvidia_settings_and_keeps_explicit_overrides() {
        for vendor in ["amd", "intel", "other", "unknown"] {
            let adapter = (vendor != "unknown").then(|| Adapter {
                name: "test adapter".into(),
                vendor: vendor.into(),
                vram_mb: 8192,
            });
            let plan = resolve(
                &GraphicsSettings::default(),
                adapter.clone(),
                &env(&[("LEONIDA_PROFILE", "proton")]),
                None,
            )
            .unwrap();
            assert_eq!(
                plan.profiles,
                [
                    "base", "proton-page-writes", "proton-uint-images",
                    "readback-order",
                ]
            );
            assert_eq!(plan.settings["LEONIDA_PAGE_WINDOW_LOCK"], "1");
            assert_eq!(plan.settings["LEONIDA_UINT_IMAGES"], "1");
            assert!(!plan.settings.contains_key("LEONIDA_PIPELINE_WAIT_CAP_MS"));
            assert!(!plan.settings.contains_key("LEONIDA_BUFFER_LOAD_GUARDS"));
            assert!(!plan.settings.contains_key("LEONIDA_THIN"));
            assert!(!plan.settings.contains_key("LEONIDA_READBACK_ORDER"));
            assert!(!plan.settings.contains_key("LEONIDA_CODE_TABLE_CHUNKS"));
            assert!(!plan.settings.contains_key("LEONIDA_AMBIENT_AUTO"));
            let explicit = resolve(
                &GraphicsSettings::default(),
                adapter,
                &env(&[
                    (
                        "LEONIDA_PROFILE",
                        "proton,nvidia-code-tables,proton-pipeline-wait",
                    ),
                    ("LEONIDA_PAGE_WINDOW_LOCK", "0"),
                    ("LEONIDA_PIPELINE_WAIT_CAP_MS", "0"),
                ]),
                None,
            )
            .unwrap();
            assert_eq!(explicit.settings["LEONIDA_CODE_TABLE_CHUNKS"], "1");
            assert_eq!(explicit.settings["LEONIDA_PAGE_WINDOW_LOCK"], "0");
            assert_eq!(explicit.settings["LEONIDA_PIPELINE_WAIT_CAP_MS"], "0");
        }
    }

    #[test]
    fn preset_members_keep_catalog_order_and_local_overrides() {
        let local = local(json!([
            { "name": "local-proton", "opt_in": true, "presets": ["proton"],
              "env": { "LEONIDA_PAGE_WINDOW_LOCK": "0" } }
        ]));
        let selected = env(&[("LEONIDA_PROFILE", "proton,readback-order")]);
        let plan = resolve(&GraphicsSettings::default(), gpu(), &selected, Some(&local)).unwrap();
        assert_eq!(plan.settings["LEONIDA_PAGE_WINDOW_LOCK"], "0");
        assert_eq!(plan.sources["LEONIDA_PAGE_WINDOW_LOCK"], "profile:local-proton");
        assert_eq!(
            plan.profiles.iter().filter(|name| *name == "readback-order").count(),
            1
        );
        for preset in ["", " proton", "none", "BASE", "1"] {
            let invalid = local_with_preset(preset);
            assert!(resolve(&GraphicsSettings::default(), gpu(), &selected, Some(&invalid)).is_err());
        }
    }

    fn local_with_preset(preset: &str) -> String {
        local(json!([{ "name": "test", "presets": [preset], "env": {} }]))
    }

    #[test]
    fn proton_pipeline_wait_is_opt_in_and_can_be_disabled_explicitly() {
        let key = "LEONIDA_PIPELINE_WAIT_CAP_MS";
        let automatic = resolve(&GraphicsSettings::default(), gpu(), &env(&[]), None).unwrap();
        assert!(!automatic.settings.contains_key(key));
        let settings = GraphicsSettings {
            profiles: Some(vec!["nvidia-code-tables".into(), "proton-pipeline-wait".into()]),
            ..Default::default()
        };
        let selected = resolve(&settings, gpu(), &env(&[]), None).unwrap();
        assert_eq!(selected.settings[key], "5000");
        assert_eq!(selected.settings["LEONIDA_CODE_TABLE_CHUNKS"], "1");
        assert_eq!(selected.sources[key], "profile:proton-pipeline-wait");
        let overridden = resolve(&settings, gpu(), &env(&[(key, "0")]), None).unwrap();
        assert_eq!(overridden.settings[key], "0");
        assert_eq!(overridden.sources[key], "environment");
    }

    #[test]
    fn explicit_profiles_are_case_insensitive_and_include_base() {
        let settings = GraphicsSettings {
            profiles: Some(vec!["missing".into()]),
            ..Default::default()
        };
        let plan = resolve(
            &settings,
            gpu(),
            &env(&[("leonida_profile", " CARD-WINDOWS , ")]),
            None,
        )
        .unwrap();
        assert_eq!(plan.profiles, ["base", "card-windows"]);
        assert_eq!(plan.settings["LEONIDA_CARD_WINDOWS_MB"], "3072");
        assert_eq!(plan.settings["LEONIDA_TEXTURE_ROOM_PERCENT"], "70");
    }

    #[test]
    fn retired_keys_still_load_and_set_nothing() {
        let settings: GraphicsSettings = toml::from_str(
            "async_present = true\nqueue2 = 4\ncopy_plain = false\nback_own_view = 'x'\n\
             indirect_gather = true\nwindow_upload = -1\nasync_submit = false\n",
        )
        .unwrap();
        assert_eq!(
            settings.retired(),
            [
                "async_present", "queue2", "copy_plain", "back_own_view", "indirect_gather",
                "window_upload",
            ]
        );
        let plan = resolve(&settings, gpu(), &env(&[]), None).unwrap();
        let mut expected = resolve(&GraphicsSettings::default(), gpu(), &env(&[]), None)
            .unwrap()
            .settings;
        expected.insert("LEONIDA_ASYNC_SUBMIT".into(), "0".into());
        assert_eq!(plan.settings, expected);
        assert!(GraphicsSettings::default().retired().is_empty());
    }

    #[test]
    fn texture_stage_mb_is_validated_and_mapped() {
        let settings = GraphicsSettings {
            texture_stage_mb: Some(512),
            ..Default::default()
        };
        let plan = resolve(&settings, gpu(), &env(&[]), None).unwrap();
        assert_eq!(plan.settings["LEONIDA_TEXTURE_STAGE_MB"], "512");
        assert_eq!(plan.sources["LEONIDA_TEXTURE_STAGE_MB"], "config");

        for bad in [0, 32, 5000] {
            let settings = GraphicsSettings {
                texture_stage_mb: Some(bad),
                ..Default::default()
            };
            assert!(
                resolve(&settings, gpu(), &env(&[]), None).is_err(),
                "{bad} must be refused"
            );
        }

        let settings = GraphicsSettings {
            texture_stage_mb: Some(512),
            ..Default::default()
        };
        let plan = resolve(
            &settings,
            gpu(),
            &env(&[("LEONIDA_TEXTURE_STAGE_MB", "256")]),
            None,
        )
        .unwrap();
        assert_eq!(plan.settings["LEONIDA_TEXTURE_STAGE_MB"], "256");
        assert_eq!(plan.sources["LEONIDA_TEXTURE_STAGE_MB"], "environment");
    }

    #[test]
    fn environment_then_toml_then_profile_and_empty_is_explicit() {
        let settings = GraphicsSettings {
            async_submit: Some(false),
            card_windows_mb: Some(2048),
            indirect_window: Some(false),
            ..Default::default()
        };
        let plan = resolve(
            &settings,
            gpu(),
            &env(&[
                ("leonida_card_windows_mb", "0"),
                ("LEONIDA_INDIRECT_WINDOW", ""),
                ("LEONIDA_JOIN_PARTS", "alt"),
                ("LEONIDA_CAPTURE", "C:/測定/capture"),
                ("LEONIDA_CONFIG", "private.toml"),
                ("LEONIDA_D3D12_WARP", "1"),
            ]),
            None,
        )
        .unwrap();
        assert_eq!(plan.settings["LEONIDA_ASYNC_SUBMIT"], "0");
        assert_eq!(plan.sources["LEONIDA_ASYNC_SUBMIT"], "config");
        assert_eq!(plan.settings["LEONIDA_CARD_WINDOWS_MB"], "0");
        assert_eq!(plan.sources["LEONIDA_CARD_WINDOWS_MB"], "environment");
        assert_eq!(plan.settings["LEONIDA_INDIRECT_WINDOW"], "");
        assert_eq!(plan.settings["LEONIDA_JOIN_PARTS"], "alt");
        assert_eq!(plan.settings["LEONIDA_CAPTURE"], "C:/測定/capture");
        assert!(!plan.settings.contains_key("LEONIDA_CONFIG"));
        assert!(!plan.settings.contains_key("LEONIDA_D3D12_WARP"));
    }

    #[test]
    fn local_order_null_and_user_overrides_preserve_all_layers() {
        let local = local(json!([
            { "name": "first", "env": {
                "LEONIDA_CARD_WINDOWS_MB": "2", "LEONIDA_INDIRECT_SINGLE": "1"
            } },
            { "name": "last", "env": {
                "LEONIDA_CARD_WINDOWS_MB": null, "LEONIDA_INDIRECT_SINGLE": "0",
                "LEONIDA_TEXTURE_ROOM_PERCENT": null
            } }
        ]));
        let settings = GraphicsSettings {
            card_windows_mb: Some(3),
            ..Default::default()
        };
        let plan = resolve(
            &settings,
            gpu(),
            &env(&[("LEONIDA_INDIRECT_SINGLE", "1")]),
            Some(&local),
        )
        .unwrap();
        assert_eq!(plan.profiles, ["base", "first", "last"]);
        assert_eq!(plan.settings["LEONIDA_CARD_WINDOWS_MB"], "3");
        assert_eq!(plan.sources["LEONIDA_CARD_WINDOWS_MB"], "config");
        assert_eq!(plan.settings["LEONIDA_INDIRECT_SINGLE"], "1");
        assert_eq!(plan.sources["LEONIDA_INDIRECT_SINGLE"], "environment");
        assert!(!plan.settings.contains_key("LEONIDA_TEXTURE_ROOM_PERCENT"));
        assert!(!plan.sources.contains_key("LEONIDA_TEXTURE_ROOM_PERCENT"));
    }

    #[test]
    fn none_retains_toml_but_measurement_off_suppresses_it() {
        for names in [
            vec![],
            vec!["NoNe".into()],
            vec!["none".into(), "missing".into()],
        ] {
            let settings = GraphicsSettings {
                profiles: Some(names),
                card_windows_mb: Some(3),
                ..Default::default()
            };
            let plan = resolve(&settings, gpu(), &env(&[]), Some("broken json")).unwrap();
            assert!(plan.profiles.is_empty());
            assert_eq!(plan.settings, env(&[("LEONIDA_CARD_WINDOWS_MB", "3")]));
        }
        let settings = GraphicsSettings {
            async_submit: Some(true),
            ..Default::default()
        };
        let plan = resolve(
            &settings,
            gpu(),
            &env(&[
                ("LEONIDA_GRAPHICS_OFF", "1"),
                ("LEONIDA_PROFILE", "missing"),
                ("LEONIDA_CARD_WINDOWS_MB", "2"),
            ]),
            Some("broken json"),
        )
        .unwrap();
        assert!(plan.profiles.is_empty());
        assert_eq!(plan.settings, env(&[("LEONIDA_CARD_WINDOWS_MB", "2")]));
    }

    #[test]
    fn empty_profile_environment_keeps_toml_selection() {
        let settings = GraphicsSettings {
            profiles: Some(vec![]),
            ..Default::default()
        };
        let plan = resolve(&settings, gpu(), &env(&[("LEONIDA_PROFILE", "")]), None).unwrap();
        assert!(plan.settings.is_empty());
        // PowerShell ignores empty entries in a comma-separated override.
        let plan = resolve(
            &settings,
            gpu(),
            &env(&[("LEONIDA_PROFILE", " , , ")]),
            None,
        )
        .unwrap();
        assert_eq!(plan.profiles, ["base"]);
    }

    #[test]
    fn sampling_profiler_switch_does_not_select_a_graphics_profile() {
        let environment = env(&[("LEONIDA_PROFILE", "1")]);
        let plan = resolve(&GraphicsSettings::default(), gpu(), &environment, None).unwrap();
        assert_eq!(plan.profiles, ["base"]);
        assert!(!plan.settings.contains_key("LEONIDA_PROFILE"));
        for (names, expected) in [
            (vec![], vec![]),
            (vec!["card-windows".into()], vec!["base", "card-windows"]),
        ] {
            let settings = GraphicsSettings {
                profiles: Some(names),
                async_submit: Some(false),
                ..Default::default()
            };
            let plan = resolve(&settings, gpu(), &environment, None).unwrap();
            assert_eq!(plan.profiles, expected);
            assert_eq!(plan.settings["LEONIDA_ASYNC_SUBMIT"], "0");
        }
        assert_eq!(environment["LEONIDA_PROFILE"], "1");
    }

    #[test]
    fn local_catalog_follows_config_and_can_be_bypassed_for_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("custom.toml");
        let path = dir.path().join("gpu-profiles.local.json");
        std::fs::write(
            &path,
            local(json!([
                { "name": "beside-config", "env": { "LEONIDA_INDIRECT_SINGLE": "1" } }
            ])),
        )
        .unwrap();
        let plan = load(
            &GraphicsSettings::default(),
            Some(&source),
            gpu(),
            &env(&[]),
        )
        .unwrap();
        assert_eq!(plan.settings["LEONIDA_INDIRECT_SINGLE"], "1");
        std::fs::write(&path, "broken json").unwrap();
        assert!(
            load(
                &GraphicsSettings::default(),
                Some(&source),
                gpu(),
                &env(&[])
            )
            .is_err()
        );
        // (the player's own settings file still applies with `none`: left out here)
        for value in [
            env(&[("LEONIDA_GRAPHICS_OFF", "1")]),
            env(&[("LEONIDA_PROFILE", "none"), ("LEONIDA_SAVED_SETTINGS", "0")]),
        ] {
            let plan = load(&GraphicsSettings::default(), Some(&source), gpu(), &value).unwrap();
            assert!(plan.settings.is_empty());
        }
    }

    #[test]
    fn matching_uses_vendor_inclusive_vram_bounds_and_name() {
        let local = local(json!([
            { "name": "fits", "match": { "vendor": "NVIDIA", "min_vram_mb": 32768,
              "max_vram_mb": 32768, "name": "*RTX [45]0?0" }, "env": {} },
            { "name": "small", "match": { "max_vram_mb": 32767 }, "env": {} },
            { "name": "large", "match": { "min_vram_mb": 32769 }, "env": {} },
            { "name": "other", "match": { "vendor": "amd" }, "env": {} },
            { "name": "opt-in", "opt_in": true, "env": { "LEONIDA_INDIRECT_SINGLE": "1" } }
        ]));
        let plan = resolve(&GraphicsSettings::default(), gpu(), &env(&[]), Some(&local)).unwrap();
        assert_eq!(plan.profiles, ["base", "fits"]);
        let plan = resolve(
            &GraphicsSettings::default(),
            None,
            &env(&[("LEONIDA_PROFILE", "OpT-In")]),
            Some(&local),
        )
        .unwrap();
        assert_eq!(plan.profiles, ["base", "opt-in"]);
        assert_eq!(plan.settings["LEONIDA_INDIRECT_SINGLE"], "1");
    }

    #[test]
    fn unknown_adapter_only_matches_unqualified_profiles() {
        let local = local(json!([
            { "name": "unqualified", "env": {} },
            { "name": "vendor", "match": { "vendor": "other" }, "env": {} },
            { "name": "name", "match": { "name": "*" }, "env": {} },
            { "name": "min", "match": { "min_vram_mb": 0 }, "env": {} },
            { "name": "max", "match": { "max_vram_mb": 99999 }, "env": {} }
        ]));
        let plan = resolve(&GraphicsSettings::default(), None, &env(&[]), Some(&local)).unwrap();
        assert_eq!(plan.profiles, ["base", "unqualified"]);
    }

    #[test]
    fn wildcard_syntax_is_case_insensitive_and_checks_whole_names() {
        for (pattern, name, expected) in [
            ("", "", true),
            ("*", "", true),
            ("?", "", false),
            ("*RTX [3-5]0?0*", "Nvidia RTX 5090", true),
            ("*RTX [3-5]0?0*", "Nvidia RTX 6090", false),
            ("RTX", "RTX 5090", false),
            ("R?X", "rtx", true),
            ("*[[]test]", "card[test]", true),
            ("[a-c-]", "-", true),
            ("**a*b*c", "aaabbbc", true),
            ("*a*b", "ba", false),
            ("*É*", "café", true),
        ] {
            assert_eq!(
                wildcard(pattern, name).unwrap(),
                expected,
                "{pattern:?}, {name:?}"
            );
        }
        for pattern in ["[", "[]", "[z-a]", "[!a]", "[^a]", "`*"] {
            assert!(wildcard(pattern, "anything").is_err(), "{pattern}");
        }
    }

    #[test]
    fn unknown_profiles_and_invalid_catalog_entries_are_errors() {
        assert!(
            resolve(
                &GraphicsSettings::default(),
                gpu(),
                &env(&[("LEONIDA_PROFILE", "missing")]),
                None
            )
            .is_err()
        );
        for key in [
            "PATH",
            "LEONIDA_CONFIG",
            "LEONIDA_GAME_DIR",
            "LEONIDA_CACHE_DIR",
            "LEONIDA_DATA_DIR",
            "LEONIDA_LOG",
            "LEONIDA_PROFILE",
            "LEONIDA_TEST_TITLES",
            "LEONIDA_KEEP_WINDOW",
            "LEONIDA_GRAPHICS_OFF",
            "LEONIDA_D3D12_WARP",
            "LEONIDA_RENDERDOC",
            "LEONIDA_RENDERDOC_OUT",
            "LEONIDA_RELAUNCHED_FROM",
            "LEONIDA_AUDIO_CAPTURE_OF",
            "LEONIDA_bad",
            "LEONIDA_X=Y",
            "LEONIDA_",
        ] {
            let local = local(json!([{ "name": "bad", "opt_in": true, "env": { (key): "1" } }]));
            assert!(
                resolve(&GraphicsSettings::default(), gpu(), &env(&[]), Some(&local)).is_err(),
                "{key}"
            );
        }
        for profile in [
            json!({ "name": "", "env": {} }),
            json!({ "name": "bad", "env": { "LEONIDA_JOIN_PARTS": "\u{0}" } }),
            json!({ "name": "bad", "match": { "min_vram_mb": 2, "max_vram_mb": 1 }, "env": {} }),
            json!({ "name": "bad", "match": { "name": "[" }, "env": {} }),
            json!({ "name": "bad", "match": { "vendor": "nvida" }, "env": {} }),
            json!({ "name": "bad", "opt-in": true, "env": {} }),
        ] {
            assert!(
                resolve(
                    &GraphicsSettings::default(),
                    gpu(),
                    &env(&[]),
                    Some(&local(json!([profile])))
                )
                .is_err()
            );
        }
    }

    #[test]
    fn toml_ranges_types_and_unknown_fields_are_checked() {
        for text in [
            "card_windows_mb = 17592186044416",
            "texture_room_percent = 49",
            "texture_room_percent = 98",
            "profiles = ['']",
        ] {
            let settings: GraphicsSettings = toml::from_str(text).unwrap();
            assert!(settings.validate().is_err(), "{text}");
        }
        for text in [
            "texture_room_percent = -1",
            "async_submit = 1",
            "copy_plian = true",
            "profiles = 'base'",
        ] {
            assert!(toml::from_str::<GraphicsSettings>(text).is_err(), "{text}");
        }
        for text in [
            "card_windows_mb = 17592186044415",
            "texture_room_percent = 50",
            "texture_room_percent = 97",
        ] {
            toml::from_str::<GraphicsSettings>(text)
                .unwrap()
                .validate()
                .unwrap();
        }
    }

    #[test]
    fn all_toml_switches_have_the_expected_environment_mapping() {
        let settings: GraphicsSettings = toml::from_str(
            "profiles = []\nasync_submit = false\nindirect_window = true\njoin_parts = true\n\
             card_rehash_runs = false\ncard_windows_mb = 4096\ntexture_room_percent = 97\n\
             texture_stage_mb = 512\n",
        )
        .unwrap();
        let plan = resolve(&settings, None, &env(&[]), None).unwrap();
        assert_eq!(
            plan.settings,
            env(&[
                ("LEONIDA_ASYNC_SUBMIT", "0"),
                ("LEONIDA_INDIRECT_WINDOW", "1"),
                ("LEONIDA_JOIN_PARTS", "1"),
                ("LEONIDA_CARD_REHASH_RUNS", "0"),
                ("LEONIDA_CARD_WINDOWS_MB", "4096"),
                ("LEONIDA_TEXTURE_ROOM_PERCENT", "97"),
                ("LEONIDA_TEXTURE_STAGE_MB", "512"),
            ])
        );
        assert!(plan.sources.values().all(|source| source == "config"));
        let json: serde_json::Value = serde_json::from_str(&plan.to_json().unwrap()).unwrap();
        assert!(json["gpu"].is_null());
        assert_eq!(json["settings"]["LEONIDA_CARD_WINDOWS_MB"], "4096");
    }

    #[test]
    fn environment_snapshot_preserves_empty_and_unicode_values() {
        let snapshot = snapshot_from([
            ("leonida_join_parts".into(), "".into()),
            ("LEONIDA_CAPTURE".into(), "C:/測定".into()),
            ("LEONIDA_PROFILE".into(), "base".into()),
            ("PATH".into(), "unrelated".into()),
        ])
        .unwrap();
        assert_eq!(
            snapshot,
            env(&[
                ("LEONIDA_JOIN_PARTS", ""),
                ("LEONIDA_CAPTURE", "C:/測定"),
                ("LEONIDA_PROFILE", "base"),
            ])
        );
    }

    #[test]
    fn environment_snapshot_rejects_non_unicode_switches() {
        #[cfg(unix)]
        let bad = {
            use std::os::unix::ffi::OsStringExt;
            std::ffi::OsString::from_vec(vec![0xff])
        };
        #[cfg(windows)]
        let bad = {
            use std::os::windows::ffi::OsStringExt;
            std::ffi::OsString::from_wide(&[0xd800])
        };
        assert!(snapshot_from([("LEONIDA_JOIN_PARTS".into(), bad.clone())]).is_err());
        assert!(snapshot_from([("LEONIDA_PROFILE".into(), bad.clone())]).is_err());
        // Unrelated variables and paths retain their OS-specific handling.
        assert!(
            snapshot_from([
                ("PATH".into(), bad.clone()),
                ("LEONIDA_GAME_DIR".into(), bad)
            ])
            .is_ok()
        );
    }
}
