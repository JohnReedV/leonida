//! Translated shaders kept on disk (decision 0003): under the configured
//! cache folder, keyed by the container's content and by the translator
//! (the BLAKE3 of its sources) and its settings, so a changed translator
//! never serves an old translation. Entries go through
//! `leonida-pipeline`'s content-addressed cache, which writes them
//! atomically; an entry that does not read back is translated again.
//!
//! The entry is our own encoding of [`HostShader`]: a field added to it
//! must be added to `encode` and `decode` too (entries of older builds
//! are ignored anyway).

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use leonida_pipeline::{Cache, Converter};
use leonida_shader::emit::{HostShader, ImageBinding, StaticSampler, UserData};
use leonida_shader::resource::RootIndexedView;
use leonida_shader::{HwStage, RootType};

static CACHE: OnceLock<Cache> = OnceLock::new();
static HITS: AtomicU64 = AtomicU64::new(0);
static MISSES: AtomicU64 = AtomicU64::new(0);

/// Keeps translated shaders in `dir` from now on.
pub fn use_shader_cache(dir: PathBuf) {
    #[cfg(windows)]
    crate::pipeline::samplers::use_folder(dir.with_file_name("pipelines"));
    match Cache::open(dir) {
        Ok(cache) => {
            let _ = CACHE.set(cache);
        }
        Err(e) => tracing::warn!(error = %e, "no shader cache"),
    }
}

/// Shaders found in the cache and translated since the start.
pub(crate) fn counts() -> (u64, u64) {
    (HITS.load(Ordering::Relaxed), MISSES.load(Ordering::Relaxed))
}

/// Translator switches whose values are part of the key ([`build`]). Without them here a run
/// with `LEONIDA_WAVE_WIDE=0` was served the translations an earlier run of the same executable
/// had cached with the switch unset.
const KEYED: &[&str] = &[
    // the form of a wave64 program
    "LEONIDA_DUAL_LANE_WAVE64",
    "LEONIDA_WAVE_WIDE",
    "LEONIDA_WAVE_DEEP_SKIPS",
    "LEONIDA_WAVE_OWN_BITS",
    "LEONIDA_WAVE_LOCAL",
    "LEONIDA_UINT_IMAGES",
    "LEONIDA_BUFFER_LOAD_GUARDS",
    "LEONIDA_CODE_TABLE_CHUNKS",
    "LEONIDA_F16_NEAREST",
    "LEONIDA_FILTER_3D",
    "LEONIDA_HELPER_OWN",
    "LEONIDA_FIRSTLANE_OWN",
    "LEONIDA_FIRST_HALF",
    "LEONIDA_STRICT_JOINS",
    "LEONIDA_MESH_OUTPUT_STRICT",
    "LEONIDA_BVH_FENCES",
    "LEONIDA_BVH_BOUNDS",
    "LEONIDA_THREAD_TICKET",
    "LEONIDA_LDS_LOOP_ATOMICS",
    "LEONIDA_LDS_BOUNDS",
    "LEONIDA_LDS_BOUNDS_EXEMPT",
    // loops of fixed count past the stage's loop cap (`emit/trips.rs`)
    "LEONIDA_FIXED_TRIPS",
    // the AMD compiler workarounds (`leonida-shader`'s `emit/amd.rs`)
    "LEONIDA_ANNOTATE_LOCAL",
    "LEONIDA_SIZE_HANDLE",
    "LEONIDA_I64_SPLIT",
    "LEONIDA_NAN_GUARD",
    // wave32 pixel and vertex programs per half wave (`emit/halves.rs`)
    "LEONIDA_PS_HALVES",
];

fn append_switches(
    bytes: &mut Vec<u8>,
    value: impl Fn(&str) -> Option<std::ffi::OsString>,
) {
    for name in KEYED {
        bytes.extend_from_slice(name.as_bytes());
        bytes.push(b'=');
        if let Some(value) = value(name) {
            bytes.extend_from_slice(value.as_encoded_bytes());
        }
        bytes.push(0);
    }
}

/// What identifies a translation beside its container: the translator
/// (the BLAKE3 of its sources, `build.rs`), the settings it runs with, and
/// what it was told of the host. Not our executable: a rebuild of anything
/// else used to translate every shader again.
fn build() -> [u8; 32] {
    // The view heap's null slot differs by host GPU: a translation cached
    // without the clamp must not be served (`host_settings` below).
    crate::descriptor::host::probe_view_limit();
    static FIXED: OnceLock<Vec<u8>> = OnceLock::new();
    let fixed = FIXED.get_or_init(|| {
        let limit = leonida_shader::emit::loop_limit();
        if limit != leonida_shader::emit::DEFAULT_LOOP_LIMIT {
            tracing::warn!(
                limit,
                "LEONIDA_SHADER_LOOP_LIMIT: translated loops stop sooner"
            );
        }
        let mut bytes = env!("LEONIDA_TRANSLATOR").as_bytes().to_vec();
        bytes.extend_from_slice(&limit.to_le_bytes());
        // Which group barriers wait is part of the translation too.
        bytes.push(leonida_shader::emit::group_sync());
        append_switches(&mut bytes, |name| std::env::var_os(name));
        // So is whether pixel programs keep the console's early depth test
        // (`LEONIDA_EARLY_DEPTH=1`): only while it is on, so that the
        // translations cached without it are still served without it.
        if leonida_shader::emit::early_depth() {
            tracing::info!(
                "LEONIDA_EARLY_DEPTH=1: pixel programs whose console code tests depth before them get the host's early depth-stencil test"
            );
            bytes.extend_from_slice(b"LEONIDA_EARLY_DEPTH=1");
            bytes.push(0);
        }
        // So is whether node tests miss every node (`LEONIDA_BVH_MISS=1`, never
        // with `LEONIDA_BVH_BUILDER=1`): what the shader crate decided from
        // both, not the variable, and only while it is on.
        if leonida_shader::emit::bvh_miss() {
            tracing::info!(
                "LEONIDA_BVH_MISS=1: ray-tracing node tests miss every node and read none"
            );
            bytes.extend_from_slice(b"LEONIDA_BVH_MISS=1");
            bytes.push(0);
        }
        // And which clean-up passes ran over the translated code.
        bytes.extend_from_slice(&leonida_shader::emit::shader_opt().to_le_bytes());
        bytes
    });
    let mut hash = blake3::Hasher::new();
    hash.update(fixed);
    for value in leonida_shader::emit::host_settings() {
        hash.update(&value.to_le_bytes());
    }
    *hash.finalize().as_bytes()
}

/// What tells one set of translations from another ([`build`]).
pub(crate) fn translation() -> [u8; 32] {
    build()
}

/// Puts the translation of `container` into the cache before any title asks
/// for it (`leonida shaders`): whether it was there already, or why it does
/// not translate. The host is opened first, as a run does: what the card
/// can do decides the form of some programs.
pub fn precompile(container: &[u8]) -> Result<bool, String> {
    let _ = crate::host::host();
    let misses = MISSES.load(Ordering::Relaxed);
    host_shader(container)?;
    // (Counts other threads' misses too: the caller only adds them up.)
    Ok(MISSES.load(Ordering::Relaxed) == misses)
}

/// The translation of a console shader container, from the cache when
/// there is one.
pub(crate) fn host_shader(container: &[u8]) -> Result<HostShader, String> {
    // (The container's shader hash as the log prints it, for the settings that name programs.)
    let translate = |c: &[u8]| {
        let hash = blake3::hash(c).to_hex();
        leonida_shader::emit::with_program(&hash[..16], || leonida_shader::emit::translate(c))
            .map_err(|e| e.to_string())
    };
    let shader = match CACHE.get() {
        Some(cache) => cached(cache, &build(), container, translate),
        None => translate(container),
    }?;
    // Its static samplers into the list every process makes them from.
    #[cfg(windows)]
    crate::pipeline::samplers::know(&shader.static_samplers);
    Ok(shader)
}

/// The cache entry's converter: the build and the container in, the
/// encoded translation out. `ran` tells a miss from a hit.
struct Translate<F> {
    translate: F,
    ran: AtomicBool,
}

impl<F: Fn(&[u8]) -> Result<HostShader, String> + Send + Sync> Converter for Translate<F> {
    fn id(&self) -> &'static str {
        "shader.dxil"
    }
    fn version(&self) -> u32 {
        // The build fingerprint in the input does the versioning.
        1
    }
    fn convert(&self, input: &[u8]) -> anyhow::Result<Vec<u8>> {
        self.ran.store(true, Ordering::Relaxed);
        let shader = (self.translate)(&input[32..]).map_err(anyhow::Error::msg)?;
        Ok(encode(&shader))
    }
}

fn cached(
    cache: &Cache,
    build: &[u8; 32],
    container: &[u8],
    translate: impl Fn(&[u8]) -> Result<HostShader, String> + Send + Sync,
) -> Result<HostShader, String> {
    let input = [&build[..], container].concat();
    let converter = Translate {
        translate,
        ran: AtomicBool::new(false),
    };
    for _ in 0..2 {
        let path = cache
            .get_or_convert(&converter, &input)
            .map_err(|e| format!("{e:#}"))?;
        if let Some(shader) = std::fs::read(&path).ok().and_then(|b| decode(&b)) {
            let (counter, what) = if converter.ran.load(Ordering::Relaxed) {
                (&MISSES, "translated and cached")
            } else {
                (&HITS, "from the cache")
            };
            counter.fetch_add(1, Ordering::Relaxed);
            tracing::debug!(path = %path.display(), "shader {what}");
            return Ok(shader);
        }
        tracing::debug!(path = %path.display(), "unreadable shader cache entry; translating again");
        let _ = std::fs::remove_file(&path);
    }
    MISSES.fetch_add(1, Ordering::Relaxed);
    (converter.translate)(container)
}

const MAGIC: &[u8; 4] = b"VSH2";
const STAGES: [HwStage; 8] = [
    HwStage::Ls,
    HwStage::Hs,
    HwStage::Es,
    HwStage::Gs,
    HwStage::Vs,
    HwStage::Ps,
    HwStage::Ms,
    HwStage::Cs,
];

fn root_code(r: RootType) -> u32 {
    match r {
        RootType::Constants => 0,
        RootType::Descriptor => 1,
        RootType::Table => 2,
        RootType::ImmediateSampler => 3,
        RootType::ResourceHeap => 4,
        RootType::SamplerHeap => 5,
        RootType::Other(x) => 6 + x,
    }
}

fn root_type(code: u32) -> RootType {
    match code {
        0 => RootType::Constants,
        1 => RootType::Descriptor,
        2 => RootType::Table,
        3 => RootType::ImmediateSampler,
        4 => RootType::ResourceHeap,
        5 => RootType::SamplerHeap,
        x => RootType::Other(x - 6),
    }
}

/// Little-endian words and length-prefixed lists.
fn encode(s: &HostShader) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    let word = |out: &mut Vec<u8>, v: u32| out.extend(v.to_le_bytes());
    let stage = STAGES.iter().position(|&x| x == s.stage).unwrap_or(0) as u32;
    word(&mut out, stage);
    word(&mut out, s.dxil.len() as u32);
    out.extend(&s.dxil);
    word(&mut out, s.user_data.len() as u32);
    for u in &s.user_data {
        for v in [u.index, u32::from(u.slot), root_code(u.root), u.dword] {
            word(&mut out, v);
        }
    }
    word(&mut out, s.samplers.len() as u32);
    for sampler in &s.samplers {
        for &v in sampler {
            word(&mut out, v);
        }
    }
    word(&mut out, s.static_samplers.len() as u32);
    for t in &s.static_samplers {
        let [u, v, w] = t.address;
        let words = [
            t.filter,
            u,
            v,
            w,
            t.mip_lod_bias.to_bits(),
            t.max_anisotropy,
            t.comparison,
            t.border,
            t.min_lod.to_bits(),
            t.max_lod.to_bits(),
        ];
        for v in words {
            word(&mut out, v);
        }
    }
    for slots in [&s.root_cbvs, &s.root_srvs, &s.root_uavs] {
        word(&mut out, slots.len() as u32);
        out.extend(slots);
    }
    word(&mut out, s.root_indexed_views.len() as u32);
    for view in &s.root_indexed_views {
        for value in [
            u32::from(view.table_slot),
            u32::from(view.constant_slot),
            view.constant_dword,
            view.byte_offset,
            u32::from(view.shift),
        ] {
            word(&mut out, value);
        }
    }
    word(&mut out, s.image_bindings.len() as u32);
    for b in &s.image_bindings {
        for value in [b.word, u32::from(b.slot), b.dword, u32::from(b.uav)] {
            word(&mut out, value);
        }
    }
    out
}

fn decode(bytes: &[u8]) -> Option<HostShader> {
    struct Reader<'a>(&'a [u8]);
    impl<'a> Reader<'a> {
        fn take(&mut self, n: usize) -> Option<&'a [u8]> {
            let (head, rest) = self.0.split_at_checked(n)?;
            self.0 = rest;
            Some(head)
        }
        fn word(&mut self) -> Option<u32> {
            Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
        }
        fn list(&mut self) -> Option<Vec<u8>> {
            let n = self.word()? as usize;
            Some(self.take(n)?.to_vec())
        }
    }
    let mut r = Reader(bytes);
    if r.take(4)? != MAGIC {
        return None;
    }
    let stage = *STAGES.get(r.word()? as usize)?;
    let dxil = r.list()?;
    let n = r.word()? as usize;
    let mut user_data = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        user_data.push(UserData {
            index: r.word()?,
            slot: u8::try_from(r.word()?).ok()?,
            root: root_type(r.word()?),
            dword: r.word()?,
        });
    }
    let n = r.word()? as usize;
    let mut samplers = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        samplers.push([r.word()?, r.word()?, r.word()?, r.word()?]);
    }
    let n = r.word()? as usize;
    let mut static_samplers = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        static_samplers.push(StaticSampler {
            filter: r.word()?,
            address: [r.word()?, r.word()?, r.word()?],
            mip_lod_bias: f32::from_bits(r.word()?),
            max_anisotropy: r.word()?,
            comparison: r.word()?,
            border: r.word()?,
            min_lod: f32::from_bits(r.word()?),
            max_lod: f32::from_bits(r.word()?),
        });
    }
    let root_cbvs = r.list()?;
    let root_srvs = r.list()?;
    let root_uavs = r.list()?;
    let n = r.word()? as usize;
    let mut root_indexed_views = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        root_indexed_views.push(RootIndexedView {
            table_slot: u8::try_from(r.word()?).ok()?,
            constant_slot: u8::try_from(r.word()?).ok()?,
            constant_dword: r.word()?,
            byte_offset: r.word()?,
            shift: u8::try_from(r.word()?).ok().filter(|&s| s < 32)?,
        });
    }
    let n = r.word()? as usize;
    if n > 64 { return None; }
    let mut image_bindings = Vec::with_capacity(n);
    for _ in 0..n {
        image_bindings.push(ImageBinding {
            word: r.word()?,
            slot: u8::try_from(r.word()?).ok()?,
            dword: r.word()?,
            uav: match r.word()? { 0 => false, 1 => true, _ => return None },
        });
    }
    let shader = HostShader {
        stage,
        dxil,
        user_data,
        samplers,
        static_samplers,
        root_cbvs,
        root_srvs,
        root_uavs,
        root_indexed_views,
        image_bindings,
    };
    (r.0.is_empty() && shader.image_bindings_valid()).then_some(shader)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shader() -> HostShader {
        HostShader {
            stage: HwStage::Ps,
            dxil: b"DXBC and the rest".to_vec(),
            user_data: vec![UserData {
                index: 8,
                slot: 1,
                root: RootType::Table,
                dword: 0,
            }],
            samplers: vec![[0x400, 0xc0_0000, 0x18f0_0000, 0]],
            static_samplers: vec![StaticSampler::from_words([
                0x400,
                0xc0_0000,
                0x18f0_0000,
                0,
            ])],
            root_cbvs: vec![2],
            root_srvs: vec![0, 3],
            root_uavs: vec![1],
            root_indexed_views: vec![RootIndexedView {
                table_slot: 1,
                constant_slot: 2,
                constant_dword: 3,
                byte_offset: 32,
                shift: 5,
            }],
            image_bindings: Vec::new(),
        }
    }

    #[test]
    fn image_binding_manifest_round_trips_and_rejects_malformed_words() {
        let mut value = shader();
        value.image_bindings = vec![ImageBinding { word: 9, slot: 1, dword: 8, uav: true }];
        assert_eq!(decode(&encode(&value)), Some(value.clone()));
        assert_eq!(value.user_data_dwords(), 12);
        for binding in [
            ImageBinding { word: 64, ..value.image_bindings[0] },
            ImageBinding { word: 8, ..value.image_bindings[0] },
            ImageBinding { slot: 64, ..value.image_bindings[0] },
            ImageBinding { slot: 2, ..value.image_bindings[0] },
            ImageBinding { dword: 1, ..value.image_bindings[0] },
            ImageBinding { dword: u32::MAX - 7, ..value.image_bindings[0] },
        ] {
            let mut bad = value.clone();
            bad.image_bindings[0] = binding;
            assert!(decode(&encode(&bad)).is_none());
        }
        for binding in [
            ImageBinding { word: 10, ..value.image_bindings[0] },
            ImageBinding { dword: 16, ..value.image_bindings[0] },
        ] {
            let mut bad = value.clone();
            bad.image_bindings.push(binding);
            assert!(decode(&encode(&bad)).is_none());
        }
        let bytes = encode(&value);
        for cut in 1..=20 { assert!(decode(&bytes[..bytes.len() - cut]).is_none()); }
        let mut bad = bytes.clone();
        let n = bad.len();
        bad[n - 4..].copy_from_slice(&2u32.to_le_bytes());
        assert!(decode(&bad).is_none());
        bad[n - 20..n - 16].copy_from_slice(&65u32.to_le_bytes());
        assert!(decode(&bad).is_none());
    }

    #[test]
    fn translations_come_back_from_the_cache() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path()).unwrap();
        let build = [7u8; 32];
        let container = b"a console container".as_slice();
        let runs = AtomicU64::new(0);
        let translate = |_: &[u8]| {
            runs.fetch_add(1, Ordering::Relaxed);
            Ok(shader())
        };
        assert_eq!(cached(&cache, &build, container, translate), Ok(shader()));
        assert_eq!(cached(&cache, &build, container, translate), Ok(shader()));
        assert_eq!(runs.load(Ordering::Relaxed), 1, "the second came from disk");

        // Another build translates again.
        assert_eq!(cached(&cache, &[8; 32], container, translate), Ok(shader()));
        assert_eq!(runs.load(Ordering::Relaxed), 2);

        // A damaged entry is a miss, translated and stored again.
        for e in walk(dir.path()) {
            std::fs::write(e, b"VSH1 broken").unwrap();
        }
        assert_eq!(cached(&cache, &build, container, translate), Ok(shader()));
        assert_eq!(runs.load(Ordering::Relaxed), 3);
        assert_eq!(cached(&cache, &build, container, translate), Ok(shader()));
        assert_eq!(runs.load(Ordering::Relaxed), 3);

        // Failures are not stored.
        let fail = |_: &[u8]| Err::<HostShader, _>("unsupported".to_owned());
        assert!(cached(&cache, &build, b"other", fail).is_err());
    }

    fn walk(dir: &std::path::Path) -> Vec<PathBuf> {
        let mut files = Vec::new();
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if e.path().is_dir() {
                files.extend(walk(&e.path()));
            } else {
                files.push(e.path());
            }
        }
        files
    }

    /// A translation made with an AMD workaround on is never served to a run with it off.
    #[test]
    fn the_amd_workarounds_are_part_of_the_key() {
        for name in [
            "LEONIDA_ANNOTATE_LOCAL",
            "LEONIDA_SIZE_HANDLE",
            "LEONIDA_I64_SPLIT",
            "LEONIDA_NAN_GUARD",
            "LEONIDA_PS_HALVES",
        ] {
            assert!(KEYED.contains(&name), "{name}");
        }
    }

    /// A translation made with fixed-count loops run in full is never served to a run without.
    #[test]
    fn fixed_trip_loops_are_part_of_the_key() {
        assert!(KEYED.contains(&"LEONIDA_FIXED_TRIPS"));
    }

    /// A program kept to its header's shared memory is never served to a run that lists it.
    #[test]
    fn the_lds_bounds_switches_are_part_of_the_key() {
        for name in ["LEONIDA_LDS_BOUNDS", "LEONIDA_LDS_BOUNDS_EXEMPT"] {
            assert!(KEYED.contains(&name), "{name}");
        }
    }

    #[test]
    fn code_table_shape_is_part_of_the_translation_key() {
        let fingerprint = |setting: Option<&str>| {
            let mut bytes = b"same translator source and host".to_vec();
            append_switches(&mut bytes, |name| {
                if name == "LEONIDA_CODE_TABLE_CHUNKS" {
                    setting.map(Into::into)
                } else {
                    None
                }
            });
            blake3::hash(&bytes)
        };
        assert_ne!(fingerprint(None), fingerprint(Some("1")));
        assert_ne!(fingerprint(Some("0")), fingerprint(Some("1")));
    }

    #[test]
    fn entries_round_trip_and_reject_damage() {
        let bytes = encode(&shader());
        assert_eq!(decode(&bytes), Some(shader()));
        assert_eq!(decode(&bytes[..bytes.len() - 1]), None);
        assert_eq!(decode(&[bytes.as_slice(), &[0]].concat()), None);
        assert_eq!(decode(b"VSH0"), None);
    }
}
