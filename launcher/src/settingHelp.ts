import { getSettingImpacts, type SettingImpact } from './controls'

export interface SettingHelpMeta {
  what: string
  helps: string
  recommended: string
  advanced?: boolean
}

/**
 * Curated everyday keys shown when the topbar switch is set to `Simple`.
 * Everything else automatically reveals when the user switches to `Advanced`
 * (or appears tagged with an `Advanced` chip during Ctrl+K search).
 */
export const SIMPLE_GRAPHICS_KEYS = new Set<string>([
  'console',
  'saveProfile',
  'display_mode',
  'resolution',
  'ultrawide',
  'hdr',
  'frame_rate',
  'gamma',
  'shadow_lift',
  'perfOverlay',
  // VRAM basics
  'texture_detail',
  'vramGuard',
  // World & quality
  'foliagePreset',
  'draw_scale',
  'crowd_density',
  'traffic_density',
  // Post-FX
  'motion_blur',
  'depth_of_field',
  'vignette',
  'aim_vignette',
  'dark_edges',
  'heat_haze',
])

export const SIMPLE_UPSCALING_KEYS = new Set<string>([
  'upscaler',
  'upscaler_mode',
  'dlssPreset',
  'ray_reconstruction',
  'upscaler_sharpener',
  'upscaler_sharpening',
  'frame_generation',
  'frame_generator',
  'reflex',
  'useMfgUnlocker',
])

/** Sections hidden cleanly in `Simple` mode (unlocked instantly by `Advanced`). */
export const ADVANCED_SECTION_IDS = new Set<string>([
  'gfx-rt-boosters',
  'gfx-experimental',
  'up-bridges',
])

/**
 * Rich, player-friendly popover copy for the `!` icon beside every setting.
 * Keeps main setting rows 1 clean line while giving instant clarity on hover/click.
 */
const CURATED_HELP: Record<string, SettingHelpMeta> = {
  autoConfig: {
    what: 'Automatically inspects your GPU model, VRAM size, and CPU core count to build a safe, flicker-free profile.',
    helps: 'Eliminates guesswork on first launch and prevents VRAM or RT crashes.',
    recommended: 'Great starting point for every PC — Balanced for sharpness, High FPS for smooth 8 GB play.',
  },
  console: {
    what: 'Selects the console render target budget and Allan performance profile (Series S/X, 1660, Bandaid CPU, or Bestia 1–3).',
    helps: 'Biggest single lever for base FPS and VRAM footprint across the entire game.',
    recommended: 'GTX 1060/1660: 1660 No-RT or Bestia 3 · 8 GB RTX: Bestia 2 (+20 FPS Hybrid) or Bestia 1 (RT ON) · 12–24 GB: Series X.',
  },
  saveProfile: {
    what: 'Switches between 3 independent story save slots with automatic backups and portable .allansave export/import.',
    helps: 'Lets you keep separate playthroughs or safely back up your progress before testing mods.',
    recommended: 'Default for most players; use Export before major tweaks or moving PCs.',
  },
  resolution: {
    what: 'Sets the output display resolution. Combined with your Upscaler Mode, determines how many internal pixels the GPU draws.',
    helps: 'Lower resolution dramatically reduces GPU load and VRAM usage.',
    recommended: 'Match your monitor native resolution (e.g. 1920×1080 or 2560×1080) and let the Upscaler handle internal scaling.',
  },
  display_mode: {
    what: 'Switches between Borderless Fullscreen (Direct Flip) and Windowed mode.',
    helps: 'Borderless avoids desktop composition overhead and lowers input latency.',
    recommended: 'Borderless for almost everyone.',
  },
  ultrawide: {
    what: 'Enables native 21:9 / 32:9 ultrawide aspect ratio with automatic HUD scaling.',
    helps: 'Removes black pillarboxes and prevents stretched menus on ultrawide displays.',
    recommended: 'Auto-enabled for 2560×1080 / 3440×1440 / 5120×1440 monitors.',
  },
  hdr: {
    what: 'Outputs native 10-bit HDR10 color to compatible displays.',
    helps: 'Richer Vice City neon highlights and deeper contrast on true HDR monitors/TVs.',
    recommended: 'On only if you have an HDR-capable display with Windows HDR enabled.',
  },
  allowTearing: {
    what: 'Allows low-latency tearing when VSync is Off (DirectX AllowTearing).',
    helps: 'Removes VSync queue latency for snappier camera response.',
    recommended: 'On with VRR/G-Sync/FreeSync monitors or Frame Generation.',
    advanced: true,
  },
  vsync: {
    what: 'Synchronizes frame presentation to your monitor refresh rate.',
    helps: 'Eliminates screen tearing on non-VRR monitors at the cost of extra input lag.',
    recommended: 'Off when using G-Sync/FreeSync or Frame Generation.',
    advanced: true,
  },
  frame_rate: {
    what: 'Caps the maximum rendered frame rate.',
    helps: 'Prevents GPU/CPU overheating, stabilizes frametimes, and gives Frame Gen steady pacing.',
    recommended: 'Uncapped (or match refresh rate) on desktop; 40–60 cap on laptops.',
  },
  gamma: {
    what: 'Adjusts overall display brightness curve live (works even with Frame Gen active).',
    helps: 'Brightens dark interiors or deepens night contrast without touching monitor buttons.',
    recommended: 'Default (2.40γ) — tune live in-game with F10.',
  },
  shadow_lift: {
    what: 'Gently lifts crushed black shadows without washing out bright skies or neon.',
    helps: 'Improves visibility in shaded alleys and interiors.',
    recommended: '0 (Off) for cinematic contrast; slight positive lift if interiors look too dark.',
  },
  perfOverlay: {
    what: 'Displays live FPS, frame time, CPU prep time, and VRAM usage on screen (toggle anytime with F9).',
    helps: 'Instantly shows whether you are GPU-limited or CPU-limited.',
    recommended: 'On while tuning; press F9 anytime in-game to hide.',
  },
  hidePipelineBanner: {
    what: 'Hides the top-of-screen "Compiling pipelines" progress bar while background compilation continues.',
    helps: 'Keeps screenshots and gameplay HUD uncluttered.',
    recommended: 'Off until your shader cache is warmed up.',
    advanced: true,
  },
  upscaler: {
    what: 'Chooses the image reconstruction engine (DLSS, FSR, XeSS, or Allan Native-FG with zero AI upscaling).',
    helps: 'Renders fewer internal pixels for huge FPS gains, or decouples Frame Gen from upscaling via Native-FG.',
    recommended: 'NVIDIA: DLSS (or Native-FG on high-end) · AMD: FSR · Intel Arc / GTX 10–16: XeSS or FSR.',
  },
  upscaler_mode: {
    what: 'Controls the internal render scale fed into the upscaler (from Ultra Performance 33% up to Native 100%).',
    helps: 'Stepping down one tier (e.g. Quality → Balanced) typically adds +15–25% base GPU FPS.',
    recommended: '8 GB GPUs: Balanced or Performance (with DLSS Preset K) · High-end: Quality, Ultra+ (85%), or Near-Native (92%).',
  },
  dlssPreset: {
    what: 'Selects the NVIDIA DLSS neural model version (Preset K = DLSS 4.5 Transformer; Preset E = classic CNN).',
    helps: 'Preset K delivers dramatically sharper roads, fences, and foliage in motion.',
    recommended: 'Preset K on RTX 20/30/40/50 GPUs.',
  },
  dlssInt8: {
    what: 'Uses experimental INT8 DLSS kernels on supported cards.',
    helps: 'Slightly faster SR inference on some RTX 30/40 cards, but conflicts with MFG-Unlocker 3×/4×.',
    recommended: 'Leave Off when using MFG-Unlocker or Frame Generation.',
    advanced: true,
  },
  ray_reconstruction: {
    what: 'Replaces standard RT denoisers with NVIDIA Tensor-Core DLSS Ray Reconstruction (requires nvngx_dlssd.dll).',
    helps: 'Produces cleaner, sharper RT reflections and lighting; saves 3–5 ms when paired with RR Denoiser Bypass.',
    recommended: 'On with Hardware RT (Bestia 1 or Series X) on RTX GPUs; Off on Hybrid Zero-RT or non-NVIDIA cards.',
  },
  upscaler_sharpener: {
    what: 'Selects the post-upscale sharpening filter (Allan Clarity, RCAS, CAS, or Off).',
    helps: 'Allan Clarity boosts surface micro-detail on cars, roads, and skin while leaving skies and clouds 100% halo-free.',
    recommended: 'Allan Clarity for every GPU.',
  },
  upscaler_sharpening: {
    what: 'Controls the strength of the active sharpening filter (0.0 to 1.0, live in F10).',
    helps: 'Recovers crisp texture definition lost during Balanced/Performance upscaling.',
    recommended: '0.4–0.6 with Allan Clarity (0.2–0.3 at Near-Native/4K).',
  },
  frame_generation: {
    what: 'Generates intermediate frames (2×, 3×, or 4×) between rendered frames.',
    helps: 'Doubles to quadruples perceived motion smoothness on 75–240 Hz monitors.',
    recommended: '2× or 3× once base FPS is 25+ (use Bestia 2/3 first if base FPS is below 20).',
  },
  frame_generator: {
    what: 'Selects which Frame Generation engine runs (DLSS-G, AMD FSR-FG, or Intel XeSS-FG).',
    helps: 'Matches your GPU vendor for lowest latency and cleanest UI/motion quality.',
    recommended: 'NVIDIA RTX 20/30/40/50: DLSS (with MFG-Unlocker) · AMD / GTX: FSR · Intel Arc: XeSS.',
  },
  reflex: {
    what: 'NVIDIA Reflex Low Latency minimizes the CPU-to-GPU render queue.',
    helps: 'Cuts mouse/controller input lag significantly — essential when Frame Generation is active.',
    recommended: 'On + Boost on all NVIDIA GPUs.',
  },
  useMfgUnlocker: {
    what: 'Enables built-in verified MFG-Unlocker to unlock native DLSS 2×–4× Frame Generation on RTX 20/30/40.',
    helps: 'Brings RTX 50-style multi-frame generation to RTX 20, 30, and 40 cards.',
    recommended: 'On for RTX 20/30/40 users (requires Streamline + MFG runtimes installed).',
  },
  foliagePreset: {
    what: 'Tunes tree tessellation, canopy shadow detail, grass LOD, and BVH foliage cost.',
    helps: 'Huge FPS boost when walking or driving through palm-heavy areas.',
    recommended: 'Performance on 6–8 GB GPUs; Balanced on 12 GB; Off (full detail) on RTX 4080/5090.',
  },
  draw_scale: {
    what: 'Scales world object and building draw distance (live in F10).',
    helps: 'Reduces both CPU draw calls and GPU vertex/shadow load in dense districts.',
    recommended: 'Default (or 0.75) on 8 GB / 6-core PCs; higher on high-end rigs.',
  },
  crowd_density: {
    what: 'Controls pedestrian density on sidewalks and beaches (live in F10).',
    helps: 'Directly cuts CPU animation/AI overhead and dynamic BLAS refits.',
    recommended: 'Default on 6+ core CPUs; lower if CPU prep time exceeds 14 ms.',
  },
  traffic_density: {
    what: 'Controls vehicle density on roads and highways (live in F10).',
    helps: 'Reduces CPU physics/AI load and GPU draw calls in Downtown Vice City.',
    recommended: 'Default on 6+ core CPUs; lower slightly for smoother Downtown 1% lows.',
  },
  rtBypass: {
    what: 'Switches between stock Hardware RT and Allan’s native compute GI/SSR modes (Hybrid Zero-RT 2.0, Hybrid RT Shadows, RC 2.5D, Hemispheric).',
    helps: 'Hybrid Zero-RT 2.0 reclaims ~18–22 ms of Gen-1 RT load (+18–25 base FPS) while keeping adaptive GI, glossy SSR, and contact shadows.',
    recommended: 'Bestia 2/3 & 8 GB Turing GPUs: Hybrid Zero-RT 2.0 · Balanced RT shadows: Hybrid RT Shadows · RTX 4070+: Off.',
    advanced: true,
  },
  rrRtBlend: {
    what: 'Skips the game’s redundant spatial RT reflection blur loop and caps temporal history when DLSS Ray Reconstruction is active.',
    helps: 'Saves ~3–5 ms/frame and eliminates double-denoised reflection smear while keeping Hardware RT ON.',
    recommended: 'Raw Bypass whenever Hardware RT + DLSS Ray Reconstruction are both ON (auto-enabled in Bestia 1).',
    advanced: true,
  },
  skipRtBuild: {
    what: 'Skips per-frame RT acceleration structure (BVH/TLAS) rebuilds and shrinks the RT pool to 1 MiB.',
    helps: 'Saves CPU + GPU build time and frees ~300–600 MB VRAM when running full RT Bypass.',
    recommended: 'On with Hybrid Zero-RT 2.0 / 1660 No-RT; Off whenever Hardware RT or Hybrid RT Shadows is active.',
    advanced: true,
  },
  vrsMode: {
    what: 'Hardware Tier-2 Variable Rate Shading — shades flat/motion regions coarsely while locking sharp edges, roads, foliage, and HUD at 1×1.',
    helps: 'Reclaims 5–12% pixel shading cost with virtually zero visible difference in Edge-Locked mode.',
    recommended: 'Edge-Locked on Turing / RDNA 2+ GPUs.',
    advanced: true,
  },
  cityGovernor: {
    what: 'Closed-loop Downtown controller that dynamically trims far RT distance and anisotropy only when frame time spikes.',
    helps: 'Prevents sudden FPS cliffs in heavy skyscraper intersections without touching visuals in open areas.',
    recommended: 'Auto on 6–8 GB GPUs; Off on high-end cards.',
    advanced: true,
  },
  rtSkipFar: {
    what: 'Skips distant 4–10 km far-field TLAS ray traces and rebuilds while keeping all near shadows, cars, and interiors 100% RT.',
    helps: 'Saves GPU ray-tracing time and VRAM with virtually invisible distant difference.',
    recommended: 'On for 8–12 GB GPUs running Hardware RT.',
    advanced: true,
  },
  rtFoliage: {
    what: 'Controls how tree/leaf geometry is treated inside Hardware RT acceleration structures.',
    helps: 'Opaque / Auto promotes static canopy leaves to fast hardware-opaque RT intersection (avoids slow Any-Hit shaders).',
    recommended: 'Auto or Opaque when running Hardware RT.',
    advanced: true,
  },
  rtMaxDist: {
    what: 'Caps the maximum distance of dynamic Hardware RT instances around the player.',
    helps: 'Cuts RT traversal cost in dense Downtown blocks.',
    recommended: '50–75 m on 8 GB GPUs; Off (stock) on RTX 4080/5090.',
    advanced: true,
  },
  nativeRtGi: {
    what: 'Uses native translated RT/GI on the seven supported ray-query programs only when all structure view bindings match.',
    helps: 'Lets the corrected LMB compiler run without the older replacements masking it. Other custom RT shaders remain available.',
    recommended: 'On by default. Turn Off and restart for A/B testing or if rendering regresses. FPS gains require GPU validation.',
    advanced: true,
  },
  rtHalfRate: {
    what: 'Schedules RT passes across frames (Balanced keeps every transient pass 100% every frame to prevent ground squares).',
    helps: 'Balanced is artifact-free; Staggered/Half/Third trade visual cleanliness for raw FPS.',
    recommended: 'Off or Balanced (avoid Staggered/Half if you see 8×8 ground squares).',
    advanced: true,
  },
  maxAnisotropy: {
    what: 'Caps anisotropic texture filtering level across world samplers.',
    helps: '16× keeps roads and signs razor-sharp at shallow angles; 8× saves slight texture bandwidth on entry GPUs.',
    recommended: '16× (Auto) on RTX/RX 6000+; 8× on GTX 1060/1660.',
    advanced: true,
  },
  vramGuard: {
    what: 'Controls automatic texture streaming pressure, single-plane 1080p UI, and over-budget mip draining.',
    helps: 'Prevents 8 GB VRAM overflow crashes and severe PCIe paging stutter.',
    recommended: 'Aggressive on 6–8 GB GPUs · Balanced on 10–12 GB · Off on 16+ GB.',
    advanced: true,
  },
  offloadColdL0: {
    what: 'Moves cold static buffers and low-priority textures to system RAM when VRAM exceeds 85%.',
    helps: 'Keeps active render targets resident in fast VRAM on 6–8 GB GPUs.',
    recommended: 'On for 6–8 GB GPUs with 16–32 GB system RAM.',
    advanced: true,
  },
  prioritizeRam: {
    what: 'Prefers physical RAM over the Windows page file (reserves 4+ GiB for Windows).',
    helps: 'Reduces streaming hitches on 32 GB RAM systems.',
    recommended: 'On with 32 GB RAM; Off on 16 GB RAM.',
    advanced: true,
  },
  downgradeFp16Rt: {
    what: 'Uses 32-bit R11G11B10F instead of 64-bit RGBA16F for alpha-free HDR render targets.',
    helps: 'Cuts HDR memory bandwidth and VRAM usage in half (requires one-time HDR shader compile).',
    recommended: 'On in Bestia 3 or 6–8 GB bandwidth-limited GPUs; Off for pure stock HDR precision.',
    advanced: true,
  },
  asyncCompute: {
    what: 'Experimental: routes title compute queues onto a dedicated D3D12 Async Compute queue and locks subrender workers to 5.',
    helps: 'Can overlap compute and graphics on some drivers, but may cause instability on certain setups.',
    recommended: 'Leave Off for maximum stability.',
    advanced: true,
  },
  neuralDenoiser: {
    what: 'Retail DirectX 12 Shader Model 6.10 DirectX Linear Algebra (dx::linalg::Matrix) Tensor Core denoiser (FP16 preferred, INT8 fallback).',
    helps: 'Offloads RT denoising to idle Tensor / Matrix Cores on SM 6.10 drivers without HDR quantization banding (auto-falls back to stock SM 6.6 if unsupported).',
    recommended: 'Enable once your GPU driver exposes SM 6.10 + DirectX Linear Algebra (check System → PC Setup).',
    advanced: true,
  },
  neuralRadianceCache: {
    what: 'Opt-in persistent temporal Multi-Bounce Neural Radiance Cache integrated into Hybrid Zero-RT 2.0 (Bestia 2 / Bestia 3).',
    helps: 'Synthesizes richer multi-bounce indirect lighting & color bleeding in shadows and alleyways using SM 6.10 dx::linalg FP16 Tensor Cores (with automatic compute fallback on SM 6.6–6.9 drivers).',
    recommended: 'Optional visual boost for Bestia 2 / Bestia 3 (~0.15 ms GPU, ~8–12 MB VRAM); toggle live in F10.',
    advanced: true,
  },
  framePacing: {
    what: 'Steps target frame rate smoothly across discrete tiers (60/50/45/40/36/30) with hysteresis.',
    helps: 'Evens out jarring frame-time jumps when NOT using Frame Generation.',
    recommended: 'Off when Frame Gen is ON; Stepped if playing native without FG.',
    advanced: true,
  },
  cacheDir: {
    what: 'Selects where compiled DXIL shaders and D3D12 pipeline blobs are stored (auto-detects existing VODKA caches).',
    helps: 'Put on an SSD/NVMe for fastest startup and zero streaming stalls.',
    recommended: 'Default (inside your Allan folder on SSD).',
  },
  motion_blur: {
    what: 'Applies camera and object motion blur during fast movement.',
    helps: 'Turning Off keeps driving and camera pans crystal clear and saves slight GPU time.',
    recommended: 'Off for sharpest image; On if you prefer cinematic console motion.',
  },
  depth_of_field: {
    what: 'Blurs distant backgrounds during cutscenes and aiming.',
    helps: 'Turning Off improves distant clarity and saves a full-screen Post-FX pass.',
    recommended: 'Personal preference — Off saves ~0.5–1 ms GPU.',
  },
  vignette: {
    what: 'Darkens the outer corners of the screen.',
    helps: 'Turning Off brightens peripheral vision and skips a Post-FX pass.',
    recommended: 'Off for clean ultrawide edges.',
  },
  aim_vignette: {
    what: 'Adds dark edge shading while aiming weapons.',
    helps: 'Turning Off keeps your full field of view bright during combat.',
    recommended: 'Personal preference.',
  },
  dark_edges: {
    what: 'Subtle screen-border darkening filter.',
    helps: 'Turning Off removes border darkening and saves minor GPU work.',
    recommended: 'Off for clean brightness.',
  },
  heat_haze: {
    what: 'Refractive heat shimmer above hot asphalt and exhausts.',
    helps: 'Turning Off removes shimmer blur and saves GPU bandwidth.',
    recommended: 'On for Vice City atmosphere; Off for maximum sharpness/FPS.',
  },
  profileGpuPasses: {
    what: 'Arms per-pass D3D12 GPU timing for the next launch only and embeds the top 25 heaviest passes into Export Logs (.zip).',
    helps: 'Shows exact millisecond bottlenecks so we can tune or optimize your setup.',
    recommended: 'Turn On only for a 2-minute benchmark run (auto-resets Off on exit).',
    advanced: true,
  },
  subrenderWorkers: {
    what: 'Sets the number of parallel CPU render-list translator threads.',
    helps: 'Balances CPU throughput vs thread-contention overhead.',
    recommended: '8 on 6C/12T or 8C/16T CPUs; 5–6 on 4-core CPUs.',
    advanced: true,
  },
  mipBias: {
    what: 'Adjusts global texture sharpness bias (more negative = sharper distant textures).',
    helps: 'Restores crisp road markings and signs under DLSS/FSR Balanced/Performance.',
    recommended: 'Auto (Allan applies safe anti-shimmer bias automatically) or -0.5 to -0.8.',
    advanced: true,
  },
  streamBudget: {
    what: 'Caps the title’s texture streaming memory pool in MiB.',
    helps: 'Prevents texture thrashing or VRAM overflow on 6–8 GB cards.',
    recommended: '2048–3600 MiB on 8 GB GPUs; 6000+ on 16 GB GPUs.',
    advanced: true,
  },
  modsEnabled: {
    what: 'Enables loading .dll and .asi plugins from the mods/ folder beside allan.exe.',
    helps: 'Toggle Off in one click to troubleshoot crashes without deleting your mods.',
    recommended: 'On if you use mods; Off for pure vanilla troubleshooting.',
  },
  igpuOffload: {
    what: 'Steers the Allan Launcher WebView2 UI onto your integrated GPU (Intel/AMD iGPU) instead of your dedicated GPU.',
    helps: 'Frees 150–300 MB of dGPU VRAM and prevents background UI rendering from stealing game frames.',
    recommended: 'On for gaming laptops and desktop CPUs with an active iGPU.',
  },
  skipIntro: {
    what: 'Skips startup publisher and rating intro videos when launching GTA VI.',
    helps: 'Gets you to the loading screen and into gameplay faster on every launch.',
    recommended: 'On for everyone.',
  },
  weatherFix: {
    what: 'Applies Allan’s sky/weather stability patch to prevent purple/colorful cloud seams and dark fog artifacts.',
    helps: 'Keeps Vice City skies and volumetric weather clean across all drivers.',
    recommended: 'On (default).',
  },
  autoMinimize: {
    what: 'Automatically minimizes the Allan Launcher window once GTA VI starts.',
    helps: 'Reduces desktop compositor overhead and keeps focus cleanly on the game.',
    recommended: 'On for laptops and 8 GB GPUs.',
  },
  gameLanguage: {
    what: 'Overrides the in-game subtitle and menu language passed to the game runtime.',
    helps: 'Lets you switch GTA VI text language without changing Windows regional settings.',
    recommended: 'Auto (uses Windows language) or pick your preferred language.',
  },
  launcherLanguage: {
    what: 'Changes the display language of the Allan Launcher interface.',
    helps: 'Translates menus, controls, and quick actions immediately.',
    recommended: 'Choose your preferred language.',
  },
  uiScale: {
    what: 'Controls the launcher text and control zoom factor.',
    helps: 'Auto keeps crisp 100% native DPI even when maximized — reflowing layouts horizontally without enlarging buttons or fonts.',
    recommended: 'Auto (100%) on most monitors; 115%–130% on 4K TVs.',
  },
  nvProfile: {
    what: 'Applies NVIDIA driver profile tweaks via allan.exe (sets a 2 GB shader cache heap; may prompt for admin approval).',
    helps: 'Prevents NVIDIA shader cache eviction stutters during long sessions.',
    recommended: 'Run once on NVIDIA GPUs.',
  },
}

function summarizeHelps(impacts: SettingImpact[], fallback: string): string {
  if (!impacts.length) return fallback
  return impacts.map(i => `${i.effect === 'pos' ? '+' : '−'}${i.target}: ${i.tip}`).join(' · ')
}

export function isAdvancedOnlyKey(key: string): boolean {
  if (CURATED_HELP[key]?.advanced) return true
  if (SIMPLE_GRAPHICS_KEYS.has(key) || SIMPLE_UPSCALING_KEYS.has(key)) return false
  return true
}

export function getSettingHelp(
  key: string,
  fallbackDesc: string,
  rawValue: unknown,
): SettingHelpMeta {
  const curated = CURATED_HELP[key]
  if (curated) return curated
  const impacts = getSettingImpacts(key, rawValue)
  return {
    what: fallbackDesc || 'Adjusts this game or runtime option.',
    helps: summarizeHelps(impacts, 'Fine-tunes visuals, responsiveness, or resource usage.'),
    recommended: 'Leave on Auto / Default unless troubleshooting or fine-tuning.',
  }
}
