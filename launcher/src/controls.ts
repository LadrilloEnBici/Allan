import type { Definition, LaunchOptions, Paths, SettingsTab } from './types'

export interface PathFieldMeta {
  key: keyof Paths
  label: string
  shortLabel: string
  optional?: boolean
  advanced?: boolean
  ext?: string
  help: string
}

export const pathFields: PathFieldMeta[] = [
  {
    key: 'gameDir',
    label: 'Game Folder',
    shortLabel: 'Game',
    help: 'Folder containing game_scarlett_master.exe',
  },
  {
    key: 'larpExe',
    label: 'Allan Core (allan.exe)',
    shortLabel: 'allan.exe',
    ext: 'exe',
    help: 'Path to allan.exe (automatically migrates legacy vodka.exe)',
  },
  {
    key: 'dataDir',
    label: 'Data Directory',
    shortLabel: 'Data',
    help: 'Saves and settings.ini',
  },
  {
    key: 'cacheDir',
    label: 'Shader Cache Directory',
    shortLabel: 'Cache',
    help: 'Compiled shaders and pipeline blobs. Selecting an original VODKA folder automatically detects and reuses its cache subfolder.',
  },
  {
    key: 'bindings',
    label: 'Mouse & Keyboard Bindings',
    shortLabel: 'Bindings',
    optional: true,
    ext: 'ini',
    help: 'Optional custom bindings.ini file',
  },
  {
    key: 'loadingScreens',
    label: 'Custom Loading Screens Folder',
    shortLabel: 'Loading',
    optional: true,
    help: 'Folder with .png / .jpg / .bmp images to loop during startup loading (defaults to loading/ next to allan.exe).',
  },
  {
    key: 'shaderReplace',
    label: 'Shader Replacements Folder',
    shortLabel: 'Shaders',
    optional: true,
    advanced: true,
    help: 'Leave blank to use bundled shader-replace/',
  },
]

export type LaunchControlType = 'segmented' | 'select' | 'toggle' | 'integer' | 'decimal' | 'slider' | 'dll'

export interface LaunchFieldMeta {
  key: keyof LaunchOptions
  label: string
  description: string
  control: LaunchControlType
  choices?: [string, string][]
  placeholder?: string
  unit?: string
  min?: number
  max?: number
  step?: number
}

const pairChoices = (...values: string[]): [string, string][] => values.map(v => [v, v])

export const launchFields: LaunchFieldMeta[] = [
  {
    key: 'anrFrameGeneration',
    label: 'Apex ANR Frame Generation (Beta V.B20)',
    description:
      'Neural frame generation (apex-compute/ANR) via Apex OptiScaler. Uses ~50% less VRAM than DLSS FG (~214 MB at 4K) and works on RTX 20/30/40/50, GTX 16, AMD, and Intel GPUs. Automatically disables MFG-Unlocker and DLSS INT8 when active to prevent conflicts.',
    control: 'segmented',
    choices: [
      ['off', 'Off'],
      ['2x', 'ANR 2×'],
      ['3x', 'ANR 3×'],
      ['4x', 'ANR 4×'],
    ],
  },
  {
    key: 'xessFrameGeneration',
    label: 'Intel XeSS Frame Generation (experimental)',
    description: 'Uses MFG Unlocker with Intel XeSS. Overrides the upscaler to DLSS, enables the DLSS FG input and Reflex at launch. Restart the game after changing. Requires an RTX GPU and the bundled Intel runtimes. Off restores the normal settings below.',
    control: 'select',
    choices: [['off', 'Off'], ['2x', 'XeSS 2x'], ['3x', 'XeSS 3x'], ['4x', 'XeSS 4x']],
  },
  {
    key: 'xessTarget30Fps',
    label: 'XeSS FG 30 FPS Console Cap',
    description: 'Locks the XeSS FG bridge final output to a steady 30 FPS (xemfgTargetAsCap=1, xemfgTargetFps=30). Best paired with XeSS 2x (15 FPS base -> 30 FPS output) for console-like pacing and cleaner shadows on 8 GB GPUs.',
    control: 'toggle',
  },
  {
    key: 'mfgMenuKey',
    label: 'MFG Unlocker menu key',
    description: 'Applied at the next game launch. Insert avoids the Allan F9/F10 menus. Keep existing preserves the shortcut chosen in MFG Unlocker.',
    control: 'select',
    choices: [['insert', 'Insert'], ['backspace', 'Backspace'], ['f11', 'F11'], ['keep', 'Keep existing']],
  },
  {
    key: 'vramGuard',
    label: 'VRAM Guard (8 GB)',
    description:
      'Caps card budget, shrinks texture heaps (16 MiB), and enables auto-mip clamping + async defrag for 8 GB GPUs.',
    control: 'segmented',
    choices: [
      ['off', 'Off'],
      ['balanced', 'Balanced'],
      ['aggressive', '8 GB XeFG'],
    ],
  },
  {
    key: 'foliagePreset',
    label: 'Trees & Shadows (FG-Friendly)',
    description:
      'Cuts heavy foliage alpha-shadow cost and shadow flicker with Frame Generation while keeping Illumination High.',
    control: 'segmented',
    choices: [
      ['off', 'Off'],
      ['balanced', 'Balanced'],
      ['performance', 'Performance'],
    ],
  },
  {
    key: 'cityGovernor',
    label: 'Big-City GPU Auto-Governor',
    description:
      'Closed-loop Downtown FPS tuner: dynamically scales TLAS distance, Tier-2 VRS, Far-TLAS bypass & RT phase with zero resolution drop (live in F10).',
    control: 'segmented',
    choices: [
      ['off', 'Off'],
      ['auto', 'Auto'],
      ['city', 'City Turbo'],
    ],
  },
  {
    key: 'maxAnisotropy',
    label: 'Anisotropic Filtering Cap',
    description:
      'Caps dynamic world texture anisotropy (zero shader rebuild). 8× cuts grazing-angle city road/skyscraper TMU bandwidth by ~30% with crisp quality.',
    control: 'segmented',
    choices: [
      ['auto', 'Auto (16×)'],
      ['8', '8×'],
      ['4', '4×'],
    ],
  },
  {
    key: 'rtMaxDist',
    label: 'RT Distance Culling (TLAS)',
    description:
      'Culls distant TLAS props past the chosen radius while preserving near buildings (<30 m) and terrain (live in F10, zero shader rebuild).',
    control: 'segmented',
    choices: [
      ['off', 'Off'],
      ['100', '100 m'],
      ['75', '75 m'],
      ['50', '50 m'],
    ],
  },
  {
    key: 'rtFoliage',
    label: 'Selective RT Foliage (City)',
    description:
      'HW Opaque skips Any-Hit shaders past 6 m; City Cull drops non-opaque foliage past 12 m while keeping buildings & cars untouched (live in F10).',
    control: 'segmented',
    choices: [
      ['off', 'Off'],
      ['opaque', 'HW Opaque'],
      ['cull', 'City Cull'],
    ],
  },
  {
    key: 'rtBypass',
    label: 'RT Bypass / GI Mode',
    description:
      'Hybrid Zero-RT 2.0 replaces heavy RTGI/Reflections/Shadows with native Radiance Cascades v2 + Half-Res Glossy SSR + Screen-Space Contact Shadows (+18–25 base FPS). Hybrid RT Shadows keeps Near RT Sun Shadows while replacing GI & Reflections with RC v2 + SSR.',
    control: 'segmented',
    choices: [
      ['off', 'Off'],
      ['hybrid_zero_rt', 'Hybrid Zero-RT 2.0'],
      ['hybrid_rt_shadows', 'Hybrid RT Shadows'],
      ['radiance_cascades', 'RC 2.5D'],
      ['hemispheric', 'Hemispheric'],
    ],
  },
  {
    key: 'rrRtBlend',
    label: 'RR Denoiser Bypass',
    description:
      'When DLSS Ray Reconstruction is ON, skips the game\'s redundant spatial RT reflection blur loop and caps temporal history so Tensor Cores denoise + upscale in one pass (+3–5 ms saved, sharper reflections).',
    control: 'segmented',
    choices: [
      ['off', 'Off'],
      ['0.5', 'Balanced (0.5)'],
      ['raw', 'Raw Bypass'],
    ],
  },
  {
    key: 'rtBypassGiIntensity',
    label: 'GI Intensity (Linear)',
    description:
      'Linear scale for hemispheric / Radiance Cascades ambient lighting (sky + ground bounce + indoor floor). Range: 0.01 to 0.25.',
    control: 'slider',
    min: 0.01,
    max: 0.25,
    step: 0.01,
  },
  {
    key: 'rtBypassHdrClamp',
    label: 'HDR Cap / Soft-Clamp',
    description:
      'Soft compression ceiling (MAX_GI) in the linear HDR buffer to prevent auto-exposure spikes or blown-out bloom. Range: 0.05 to 0.50.',
    control: 'slider',
    min: 0.05,
    max: 0.5,
    step: 0.01,
  },
  {
    key: 'skipRtBuild',
    label: 'Skip RT BVH Build',
    description:
      'Skips per-frame BuildRaytracingAccelerationStructure updates (LARP_SKIP_RT_BUILD=1) and shrinks the RT pool to 1 MiB using a dummy TLAS. Saves GPU/CPU time and ~300–600 MB VRAM when running full RT Bypass.',
    control: 'toggle',
  },
  {
    key: 'neuralDenoiser',
    label: 'Neural Denoiser (SM 6.10 LinAlg FP16/INT8)',
    description:
      'Offloads RT denoising to hardware Tensor/Matrix Cores using retail DirectX 12 SM 6.10 dx::linalg (prefers FP16 for zero HDR banding, falls back to INT8 or stock SM 6.6 if unsupported).',
    control: 'toggle',
  },
  {
    key: 'neuralRadianceCache',
    label: 'Neural Radiance Cache (Hybrid GI Multi-Bounce)',
    description:
      'Adds a persistent temporal Multi-Bounce Radiance Cache inside Hybrid Zero-RT 2.0 (Bestia 2 / Bestia 3). Automatically accelerates its 16×16 FP16 MLP on SM 6.10 dx::linalg Tensor Cores when supported, or runs an artifact-free compute fallback on current drivers (live in F10).',
    control: 'toggle',
  },
  {
    key: 'nativeRtGi',
    label: 'Native RT / GI (Selective)',
    description: 'Prefer corrected native ray-query shaders when their bindings are verified. Turn Off to use the legacy RT/GI replacements for comparison. Requires restart.',
    control: 'toggle',
  },
  {
    key: 'rtHalfRate',
    label: 'RT Phase Scheduler',
    description:
      'Balanced (artifact-free) half-rates persistent world IrradianceCache probes + HW-opaque foliage while keeping glass reflections & shadows 100%. Staggered/Half/Third are experimental.',
    control: 'segmented',
    choices: [
      ['off', 'Full'],
      ['balanced', 'Balanced'],
      ['staggered', 'Staggered'],
      ['half', 'Half'],
      ['third', 'Third'],
    ],
  },
  {
    key: 'rtSkipFar',
    label: 'Far-Field TLAS Bypass',
    description:
      'Skips verified 4–10 km far-field TLAS traces AND far-TLAS GPU rebuilds while keeping near shadows, cars, and interiors 100% RT (live in F10).',
    control: 'toggle',
  },
  {
    key: 'downgradeFp16Rt',
    label: '32-bit HDR Render Targets (R11G11B10F)',
    description:
      'Promotes alpha-free console HDR targets (R9G9B9E5) to 32-bit R11G11B10_FLOAT instead of 64-bit RGBA16F (LARP_DOWNGRADE_FP16_RT=1). Cuts HDR render-target VRAM and memory bandwidth in half across the HDR/upscaler/sharpening pipeline with no alpha loss.',
    control: 'toggle',
  },
  {
    key: 'asyncCompute',
    label: 'True D3D12 Async Compute (Experimental)',
    description:
      'Experimental: routes the title\'s compute queues onto a dedicated D3D12 Compute command queue (LARP_ASYNC_COMPUTE=1) and forces Subrender Workers to 5. Leave Off for maximum stability (default VODKA already uses a dedicated second queue safely).',
    control: 'toggle',
  },
  {
    key: 'vrsMode',
    label: 'Variable Rate Shading (VRS)',
    description:
      'Edge-Locked / Adaptive / City SRI (Tier 2): 16×16 contrast+motion VRS on 1–2 RT depth passes while keeping G-Buffer, foliage, HUD & sharp edges native 1×1 (live in F10).',
    control: 'segmented',
    choices: [
      ['off', 'Off'],
      ['edge-locked', 'Edge-Locked'],
      ['adaptive', 'Adaptive'],
      ['adaptive-city', 'City SRI'],
      ['1x2', '1×2'],
      ['2x2', '2×2'],
    ],
  },
  {
    key: 'offloadColdL0',
    label: 'Offload Cold Assets to RAM (L0)',
    description:
      'Demotes cold static buffers and low-priority streamed textures to system RAM above 85% VRAM so render targets stay resident.',
    control: 'toggle',
  },
  {
    key: 'prioritizeRam',
    label: 'Prioritize RAM Over Page File',
    description:
      'Keeps game memory and shader caches in physical RAM (reserves 4+ GiB for Windows) to reduce streaming hitches on 16+ GB systems.',
    control: 'toggle',
  },
  {
    key: 'framePacing',
    label: 'Step Frame Pacing',
    description:
      'Smooths frame times by stepping dynamically between 60 / 50 / 45 / 40 / 36 / 30 FPS with hysteresis (p85 + offset) to reduce micro-stutter in heavy areas (LARP_FRAME_PACING=stepped).',
    control: 'segmented',
    choices: [
      ['off', 'Off'],
      ['stepped', 'Stepped (Smoothed)'],
    ],
  },
  {
    key: 'framePacingOffsetMs',
    label: 'Frame Pacing Latency Offset (ms)',
    description:
      'Extra millisecond margin added to the p85 frame time before choosing a target step (LARP_FRAME_PACING_OFFSET_MS). Values around 1.0–2.0 ms reduce oscillation with minimal added latency.',
    control: 'slider',
    min: 0.0,
    max: 4.0,
    step: 0.1,
    unit: 'ms',
  },
  {
    key: 'scanRtgi',
    label: 'Scan RTGI & Denoiser Shaders',
    description:
      'Diagnostic mode (LARP_SCAN_RTGI=1): captures compute dispatches across the first 120 frames, identifies RTGI/Denoiser shaders and their bindings (tables, SRV/UAV, RTAS), and writes rtgi_scan_report.json beside vodka.exe.',
    control: 'toggle',
  },
  {
    key: 'profileGpuPasses',
    label: 'Profile GPU Passes (1 session)',
    description:
      'Enables per-pass D3D12 GPU timing (LARP_CARD_TIMES=1) for the next launch only, embeds the top 25 heaviest passes into Export Logs (.zip), and auto-resets Off on exit.',
    control: 'toggle',
  },
  {
    key: 'console',
    label: 'Console Profile',
    description:
      'Series S / 1660 / Bandaid / Series X profiles plus Bestia 1 (Hardware RT + RR Denoiser Bypass), Bestia 2 (Hybrid Zero-RT 2.0 + SSR), and Bestia 3 (Max FPS Overdrive).',
    control: 'segmented',
    choices: [
      ['series-s', 'Series S'],
      ['series-s-1660', '1660 No-RT'],
      ['series-s-1660-rt', '1660 RT'],
      ['series-s-bandaid', 'Bandaid CPU'],
      ['series-x', 'Series X'],
      ['bestia-1', 'Bestia 1'],
      ['bestia-2', 'Bestia 2'],
      ['bestia-3', 'Bestia 3'],
    ],
  },
  {
    key: 'saveProfile',
    label: 'Savegame Profile',
    description:
      'Auto-backs up story saves into save-profiles/ before launch and on exit, and supports portable .allansave export & import.',
    control: 'segmented',
    choices: [
      ['default', 'Default'],
      ['profile-2', 'Profile 2'],
      ['profile-3', 'Profile 3'],
    ],
  },
  {
    key: 'useMfgUnlocker',
    label: 'Built-in MFG-Unlocker',
    description: 'Automatically unlocks native Streamline DLSS Frame Generation (2×–4×) on GeForce RTX 20/30/40 GPUs.',
    control: 'toggle',
  },
  {
    key: 'perfOverlay',
    label: 'Performance Overlay',
    description: 'Shows frame time, FPS, and VRAM usage on screen (toggle anytime with F9).',
    control: 'toggle',
  },
  {
    key: 'hidePipelineBanner',
    label: 'Hide Compiling Pipelines Banner',
    description: 'Hides the top-of-screen "Compiling pipelines" progress bar while keeping background pipeline compilation active.',
    control: 'toggle',
  },
  {
    key: 'dsTriggers',
    label: 'DualSense Adaptive Triggers',
    description: 'Sends the game\'s own PS5 trigger effects to L2/R2 (gun resistance, the throttle notch in cars), with the PS5 rumble curve and the light bar. USB and Bluetooth; turns on by itself when a DualSense is connected.',
    control: 'toggle',
  },
  {
    key: 'dsTriggerStrength',
    label: 'Trigger Strength',
    description: 'How stiff the adaptive triggers feel.',
    control: 'select',
    choices: [
      ['strong', 'Strong (PS5)'],
      ['medium', 'Medium'],
      ['weak', 'Weak'],
      ['off', 'Off'],
    ],
  },
  {
    key: 'dsLightbar',
    label: 'Light Bar',
    description: 'Dynamic follows the game (police lights flash red and blue, as on PS5).',
    control: 'select',
    choices: [
      ['dynamic', 'Dynamic (game)'],
      ['off', 'Off'],
      ['blue', 'Blue'],
      ['red', 'Red'],
      ['amber', 'Amber'],
      ['magenta', 'Magenta'],
      ['white', 'White'],
    ],
  },
  {
    key: 'dsHaptics',
    label: 'DualSense Haptics (USB)',
    description: 'Plays the game\'s PS5 haptic effects on the controller\'s actuators. USB cable only; the controller speaker stays silent.',
    control: 'toggle',
  },
  {
    key: 'ultrawide',
    label: 'Ultrawide (DLSS-Scaled)',
    description: 'Loads the bundled VI-Ultrawide mod by outcome (21:9, 32:9) with fitted HUD, menus, and FOV, scaled internally by DLSS/FSR. Pick a custom 21:9/32:9 output in Resolution or leave Resolution on Auto for your monitor\'s native size.',
    control: 'toggle',
  },
  {
    key: 'allowTearing',
    label: 'Allow Tearing (VRR / Low Latency)',
    description: 'Uses DXGI tearing presents for lowest latency and G-SYNC/FreeSync. Turn Off if you see a horizontal tear line on non-VRR or hybrid laptop displays.',
    control: 'toggle',
  },
  {
    key: 'vsync',
    label: 'VSync',
    description: 'Locks presents to your display refresh (sync interval 1) to eliminate screen tearing, including with DLSS Frame Generation when supported by your driver.',
    control: 'toggle',
  },
  {
    key: 'gameLanguage',
    label: 'Game Language',
    description: 'Overrides the in-game text and subtitle language (LARP_GAME_LANGUAGE). Leave on System Default to match Windows.',
    control: 'select',
    choices: [
      ['auto', 'System Default'],
      ['en-US', 'English'],
      ['fr-FR', 'Français'],
      ['de-DE', 'Deutsch'],
      ['it-IT', 'Italiano'],
      ['es-ES', 'Español (España)'],
      ['es-MX', 'Español (Latinoamérica)'],
      ['pt-BR', 'Português (Brasil)'],
      ['pt-PT', 'Português (Portugal)'],
      ['ru-RU', 'Русский'],
      ['pl-PL', 'Polski'],
      ['ko-KR', '한국어'],
      ['zh-CN', '简体中文'],
      ['zh-TW', '繁體中文'],
    ],
  },
  {
    key: 'autoMinimize',
    label: 'Minimize Launcher While Playing',
    description: 'Minimizes the launcher window when the game starts and restores it on exit. Also prevents the launcher window from interfering with NVIDIA Instant Replay.',
    control: 'toggle',
  },
  {
    key: 'igpuOffload',
    label: 'iGPU Offload (Launcher UI)',
    description:
      'Steers the launcher WebView2 GPU process to your integrated Intel/AMD iGPU on next launch (low-power preference), keeping discrete GPU VRAM and video/3D engines free for the game and QuickSync recording.',
    control: 'toggle',
  },
  {
    key: 'skipIntro',
    label: 'Skip Intro Movies',
    description: 'Jumps straight past startup logos to the title screen.',
    control: 'toggle',
  },
  {
    key: 'weatherFix',
    label: 'Dynamic Weather Fix (Experimental)',
    description: 'Fixes stuck weather locks, seasonal schedule progression, and day-0 forecast wraparound (ported from sov87/larp-weather-fix). Off by default.',
    control: 'toggle',
  },
  {
    key: 'lazyPipelines',
    label: 'Lazy Pipeline Compilation',
    description: 'Developer/benchmark shortcut — keep Off for normal gameplay to avoid 2–8s single-threaded compile freezes.',
    control: 'toggle',
  },
  {
    key: 'subrenderWorkers',
    label: 'Subrender Workers',
    description: 'Parallel command recording threads supported by the engine (valid range: 5–8; 5 = stock title threads, 8 = max).',
    control: 'segmented',
    choices: [
      ['5', '5 (Stock)'],
      ['6', '6'],
      ['7', '7'],
      ['8', '8 (Max)'],
    ],
  },
  {
    key: 'dlssPreset',
    label: 'DLSS Render Preset',
    description: 'Transformer / CNN render preset for DLSS. Layer defaults to Preset K.',
    control: 'select',
    choices: [['default', 'Default (K)'], ...pairChoices('M', 'L', 'K', 'J', 'E', 'D', 'C', 'B', 'A')],
  },
  {
    key: 'dlssInt8',
    label: 'DLSS INT8 Acceleration (RTX 20/30)',
    description: 'Hardware INT8 Tensor Core kernels for DLSS SR & Ray Reconstruction on RTX 20/30 GPUs (dlssg_sm86). Auto accelerates RR (all modes) & SR Performance/Ultra Perf; Preset M/L forces INT8 on all quality modes including Quality. With the MFG Unlocker on, the INT8 package does DLSS frame generation itself and the Unlocker is not loaded (the two crash together).',
    control: 'select',
    choices: [
      ['off', 'Off (Stock FP16)'],
      ['auto-precision', 'Auto · Precision (INT8)'],
      ['auto-performance', 'Auto · Performance (INT8 2:4)'],
      ['m-int8', 'Preset M · Precision (INT8)'],
      ['m-perf', 'Preset M · Performance (INT8 2:4)'],
      ['l-int8', 'Preset L · Precision (INT8)'],
      ['l-perf', 'Preset L · Performance (INT8 2:4)'],
    ],
  },
  {
    key: 'mipBias',
    label: 'Texture Mip Bias',
    description: 'Overrides layer texture mip bias. Negative values make textures sharper.',
    control: 'decimal',
    placeholder: 'Auto',
  },
  {
    key: 'streamBudget',
    label: 'Stream Budget',
    description: 'Caps texture and geometry streaming memory requested by the title.',
    control: 'integer',
    min: 1,
    placeholder: 'Default',
    unit: 'MB',
  },
  {
    key: 'cardBudget',
    label: 'Card VRAM Budget',
    description: 'Caps the VRAM allocation budget used by the compatibility layer.',
    control: 'integer',
    min: 1,
    placeholder: 'Default',
    unit: 'MB',
  },
  {
    key: 'keptMipsMb',
    label: 'Texture Retention Cache Budget',
    description: 'Optional MiB cap (LARP_KEPT_MIPS_MB) for keeping streamed texture mips resident in VRAM. Leave blank for Auto (128–512 MiB); 16–32 GB GPUs can raise this (e.g. 1024–2048) to reduce re-uploads.',
    control: 'integer',
    min: 1,
    placeholder: 'Auto',
    unit: 'MiB',
  },
  {
    key: 'dstorageCacheGb',
    label: 'DirectStorage Cache Cap',
    description: 'Maximum decoded data kept in the DirectStorage disk cache.',
    control: 'integer',
    min: 0,
    placeholder: '256',
    unit: 'GB',
  },
  {
    key: 'mfgUnlocker',
    label: 'Custom MFG-Unlocker DLL',
    description: 'Optional override DLL path. Leave blank to use the built-in verified mfg/MFGUnlocker.dll.',
    control: 'dll',
  },
  {
    key: 'ultimateEdition',
    label: 'Ultimate Edition',
    description: 'Owned add-on entitlement · 9PN4LLBR8RCH',
    control: 'toggle',
  },
  {
    key: 'viceCityPack',
    label: 'Vice City Pack',
    description: 'Owned add-on entitlement · 9PLVSSH8849X',
    control: 'toggle',
  },
]

export const settingsTabs: { id: SettingsTab; label: string; advancedOnly?: boolean }[] = [
  { id: 'graphics', label: 'Graphics' },
  { id: 'upscaling', label: 'Upscaling & FG' },
  { id: 'external_fg', label: 'External FG' },
  { id: 'advanced', label: 'Advanced', advancedOnly: true },
]

export interface KeybindActionMeta {
  key: string
  label: string
  pad: string
  description: string
}

export interface KeybindGroupMeta {
  title: string
  collapsible?: boolean
  actions: KeybindActionMeta[]
}

export const sprintModeOptions: SegmentedOption[] = [
  { value: 'tap', label: 'Tap A' },
  { value: 'holda', label: 'Hold A' },
  { value: 'click', label: 'Click LS' },
  { value: 'hold', label: 'Hold LS' },
]

export const promptStyleOptions: SegmentedOption[] = [
  { value: 'auto', label: 'Auto (PC)' },
  { value: 'keys', label: 'PC Keys' },
  { value: 'xbox', label: 'Xbox' },
  { value: 'playstation', label: 'PlayStation' },
]

export const autoCenterOptions: SegmentedOption[] = [
  { value: 'auto', label: 'Auto (1.5s)' },
  { value: 'off', label: 'Off' },
  { value: 'on', label: 'Stock' },
]

export const keybindGroups: KeybindGroupMeta[] = [
  {
    title: 'Native PC Actions',
    actions: [
      { key: 'Headlights', label: 'Headlights', pad: 'Native', description: 'Toggles vehicle headlights without ducking (H by default).' },
      { key: 'QuickThrow', label: 'Quick Throw / Detonate', pad: 'Native', description: 'Throws equipped throwable while aiming and detonates explosives (G by default).' },
      { key: 'SwitchShoulder', label: 'Swap Camera Shoulder', pad: 'Native', description: 'Swaps left/right aiming shoulder without jumping (X by default).' },
      { key: 'Dive', label: 'Dive Underwater', pad: 'Native', description: 'Dives underwater while swimming (Ctrl by default).' },
      { key: 'VehicleAim', label: 'Drive-By Aim', pad: 'Native', description: 'Aims from cars and boats without braking or opening the Weapon Wheel (RMB by default).' },
      { key: 'Focus', label: 'Focus / Special Ability', pad: 'LS+RS', description: 'Single-button Focus / Special trigger (CapsLock or Mouse4 by default).' },
    ],
  },
  {
    title: 'Vehicles & Aircraft',
    actions: [
      { key: 'Handbrake', label: 'Handbrake', pad: 'Car A', description: 'Car handbrake while driving; Space stays Jump on foot and boats.' },
      { key: 'AircraftYawLeft', label: 'Aircraft Yaw Left', pad: 'Air X', description: 'Rudder yaw left while flying planes, helicopters, or blimps (Q by default).' },
      { key: 'AircraftYawRight', label: 'Aircraft Yaw Right', pad: 'Air B', description: 'Rudder yaw right while flying planes, helicopters, or blimps (E by default).' },
    ],
  },
  {
    title: 'Movement & Sprint',
    actions: [
      { key: 'MoveUp', label: 'Move Forward / Accelerate', pad: 'LS Up', description: 'Walk, run, or accelerate vehicles forward.' },
      { key: 'MoveDown', label: 'Move Backward / Brake', pad: 'LS Down', description: 'Walk backward or brake/reverse vehicles.' },
      { key: 'MoveLeft', label: 'Move Left / Steer Left', pad: 'LS Left', description: 'Strafe or steer left.' },
      { key: 'MoveRight', label: 'Move Right / Steer Right', pad: 'LS Right', description: 'Strafe or steer right.' },
      { key: 'Sprint', label: 'Auto-Sprint Key (Optional)', pad: 'Sprint', description: 'Optional extra auto-sprint key (Shift already sprints via A on Classic scheme).' },
    ],
  },
  {
    title: 'Combat & Actions',
    actions: [
      { key: 'RT', label: 'Fire / Attack', pad: 'RT', description: 'Primary trigger (shoot on foot, fire in vehicles).' },
      { key: 'LT', label: 'Aim / Brake', pad: 'LT', description: 'Left trigger (aim on foot, cinematic speed down).' },
      { key: 'A', label: 'Run / Sprint / Confirm', pad: 'A', description: 'Hold Shift to run/sprint on Classic scheme; Enter confirms menus.' },
      { key: 'B', label: 'Reload / Cancel / Melee', pad: 'B', description: 'Reload weapon, melee, or go back in menus.' },
      { key: 'X', label: 'Jump / Climb / Boat Jump', pad: 'X', description: 'Jump, climb, boat jump, or Cinematic Auto Drive.' },
      { key: 'Y', label: 'Enter / Exit Vehicle', pad: 'Y', description: 'Enter, hijack, or exit vehicles.' },
      { key: 'LB', label: 'Weapon Wheel', pad: 'LB', description: 'Hold Tab for Weapon Wheel (mouse selects; scroll cycles items).' },
      { key: 'RB', label: 'Cover / Car Fire', pad: 'RB', description: 'Take cover on foot or fire from vehicles.' },
      { key: 'LS', label: 'Crouch / Horn / Gear', pad: 'LS', description: 'Crouch on foot, horn in cars, landing gear in aircraft.' },
      { key: 'RS', label: 'Look Behind', pad: 'RS', description: 'Look behind on foot and in vehicles (C or Middle Click).' },
    ],
  },
  {
    title: 'Menus & D-Pad',
    actions: [
      { key: 'Menu', label: 'Pause Menu', pad: 'Menu', description: 'Opens the game pause menu and map.' },
      { key: 'View', label: 'Change Camera', pad: 'View', description: 'Cycles camera distance and first-person view.' },
      { key: 'DpadUp', label: 'D-Pad Up / Phone', pad: 'D-Up', description: 'Opens phone / navigates up.' },
      { key: 'DpadDown', label: 'D-Pad Down', pad: 'D-Down', description: 'Character wheel / radar zoom.' },
      { key: 'DpadLeft', label: 'D-Pad Left', pad: 'D-Left', description: 'Left contextual action / radio.' },
      { key: 'DpadRight', label: 'Interact / D-Pad Right', pad: 'D-Right', description: 'Context interact, partner menu, and headlights fallback (E or Right).' },
    ],
  },
  {
    title: 'Minigame Right-Stick Controls',
    collapsible: true,
    actions: [
      { key: 'RightStickMouse', label: 'Hold for Mouse Right-Stick', pad: '360° RS', description: 'Hold Alt to steer the 360° Right Stick with mouse during hotwiring, lockpicking, or fishing (auto-activates in detected minigames).' },
      { key: 'LookUp', label: 'Right Stick Up', pad: 'RS Up', description: 'Keyboard Right Stick up fallback (I by default).' },
      { key: 'LookDown', label: 'Right Stick Down', pad: 'RS Down', description: 'Keyboard Right Stick down fallback (K by default).' },
      { key: 'LookLeft', label: 'Right Stick Left', pad: 'RS Left', description: 'Keyboard Right Stick left fallback (J by default).' },
      { key: 'LookRight', label: 'Right Stick Right', pad: 'RS Right', description: 'Keyboard Right Stick right fallback (L by default).' },
    ],
  },
]

export interface SettingSectionGroup {
  id: string
  title: string
  subtitle: string
  keys: string[]
  experimental?: boolean
  collapsible?: boolean
}

/** World detail & population: lower to cut CPU load in the city and foliage GPU/FG cost. */
export const worldFields: string[] = ['foliagePreset', 'draw_scale', 'crowd_density', 'traffic_density']

/** Structured Graphics tab groups (chunked for fast visual scanning). */
export const graphicsSections: SettingSectionGroup[] = [
  {
    id: 'gfx-display',
    title: 'Display & Output',
    subtitle: 'Console target, screen mode, resolution, tearing, VSync, frame cap, and HUD.',
    keys: ['console', 'saveProfile', 'display_mode', 'resolution', 'ultrawide', 'hdr', 'allowTearing', 'vsync', 'frame_rate', 'gamma', 'shadow_lift', 'fov_third_on_foot', 'fov_third_vehicle', 'fov_first_on_foot', 'fov_first_vehicle', 'perfOverlay', 'hidePipelineBanner'],
  },
  {
    id: 'gfx-rt-boosters',
    title: 'Allan GPU & Big-City Boosters',
    subtitle: 'Zero shader rebuild — dynamic Downtown auto-governor, ultrawide Tier-2 VRS, sampler bandwidth & RT optimizers.',
    keys: ['cityGovernor', 'vrsMode', 'nativeRtGi', 'rtHalfRate', 'rtSkipFar', 'maxAnisotropy', 'rtMaxDist', 'rtFoliage'],
  },
  {
    id: 'gfx-vram',
    title: 'VRAM & Memory',
    subtitle: 'Recommended for 8 GB GPUs to prevent texture stutters and out-of-memory resets.',
    keys: ['texture_detail', 'vramGuard', 'offloadColdL0', 'prioritizeRam'],
  },
  {
    id: 'gfx-world',
    title: 'World & Performance',
    subtitle: 'Applied live — lower draw distance, crowds, or traffic to cut CPU load in the city.',
    keys: worldFields,
  },
  {
    id: 'gfx-postfx',
    title: 'Post-Processing & Camera',
    subtitle: 'Screen-space lens and motion effects.',
    keys: ['motion_blur', 'depth_of_field', 'vignette', 'aim_vignette', 'dark_edges', 'heat_haze'],
  },
  {
    id: 'gfx-experimental',
    title: 'Experimental GPU & Ray Tracing',
    subtitle: 'Optional driver/shader overrides — leave Off for maximum stability and clean water/HDR.',
    keys: [
      'rtBypass',
      'rrRtBlend',
      'rtBypassGiIntensity',
      'rtBypassHdrClamp',
      'skipRtBuild',
      'downgradeFp16Rt',
      'asyncCompute',
      'neuralDenoiser',
      'neuralRadianceCache',
      'framePacing',
      'framePacingOffsetMs',
    ],
    experimental: true,
    collapsible: true,
  },
]

/** Flat Graphics tab key list (kept for reset-tab & search indexing). */
export const graphicsTabFields: string[] = graphicsSections
  .filter(s => s.id !== 'gfx-postfx')
  .flatMap(s => s.keys)

/** DualSense options shown on the Controls page. */
export const dualsenseFields: string[] = ['dsTriggers', 'dsTriggerStrength', 'dsLightbar', 'dsHaptics']

/** Post-processing & screen effect toggles shown under Graphics. */
export const postfxFields: string[] = [
  'motion_blur',
  'depth_of_field',
  'vignette',
  'aim_vignette',
  'dark_edges',
  'heat_haze',
]

/** Structured Upscaling & Frame Gen groups in logical pipeline order. */
export const upscalingSections: SettingSectionGroup[] = [
  {
    id: 'up-sr',
    title: 'Super Resolution (DLSS / FSR / XeSS)',
    subtitle: 'Internal render scaling, DLSS model preset, and post-upscale sharpening.',
    keys: ['upscaler', 'upscaler_mode', 'dlssPreset', 'ray_reconstruction', 'upscaler_sharpening', 'upscaler_sharpener'],
  },
  {
    id: 'up-fg',
    title: 'Frame Generation & Latency',
    subtitle: 'Native Streamline DLSS, Intel XeSS 3.0.2, or FSR frame generation and NVIDIA Reflex pacing.',
    keys: ['frame_generation', 'frame_generator', 'useMfgUnlocker', 'reflex', 'mfgMenuKey'],
  },
  {
    id: 'up-bridges',
    title: 'Alternative Frame-Gen Bridges',
    subtitle: 'Optional third-party FG bridges and INT8 experiments for RTX 20/30.',
    keys: ['xessFrameGeneration', 'xessTarget30Fps', 'anrFrameGeneration', 'dlssInt8'],
    experimental: true,
    collapsible: true,
  },
]

/** Flat Upscaling & Frame Gen tab fields (kept for reset-tab & search indexing). */
export const upscalingTabFields: string[] = upscalingSections.flatMap(s => s.keys)

/** Keys tagged with an inline Experimental badge in the UI. */
export const experimentalSettingKeys = new Set<string>([
  'asyncCompute',
  'downgradeFp16Rt',
  'rtBypass',
  'neuralDenoiser',
  'neuralRadianceCache',
  'framePacing',
  'xessFrameGeneration',
  'anrFrameGeneration',
  'dlssInt8',
  'ray_reconstruction',
  'depth_of_field',
  'vignette',
  'aim_vignette',
  'dark_edges',
  'heat_haze',
])

/** Game & everyday paths tab (launch preference + core user directories). */
export const gameTabLaunchFields: string[] = ['gameLanguage', 'autoMinimize', 'igpuOffload', 'skipIntro', 'weatherFix']
export const gameTabPathKeys: (keyof Paths)[] = ['gameDir', 'larpExe', 'dataDir', 'cacheDir', 'loadingScreens', 'bindings']

/** Advanced tuning fields moved cleanly out of everyday tabs. */
export const advancedEngineFields: string[] = [
  'lazyPipelines',
  'subrenderWorkers',
  'mipBias',
  'streamBudget',
  'cardBudget',
  'keptMipsMb',
  'dstorageCacheGb',
  'profileGpuPasses',
  'scanRtgi',
  'scaling_mode',
  'taa',
  'motion_blur_limit',
  'motion_blur_scale',
  'sync_interval',
]

export const advancedOverrideFields: string[] = ['mfgUnlocker', 'ultimateEdition', 'viceCityPack']

/** Friendly player-facing description overrides for common settings.ini fields. */
export const friendlyDescriptions: Record<string, string> = {
  display_mode: 'Borderless fills the whole monitor with Direct Flip and instant Alt+Tab (default). Windowed uses a standard movable frame. Alt+Enter toggles anytime.',
  hdr: 'HDR10 output (BT.2020 PQ). Requires Windows HDR enabled on an HDR display; falls back cleanly to SDR otherwise (applies on next launch).',
  resolution: 'Output display resolution. 16:10 sizes (2560×1600, 1920×1200, ...) turn on the bundled any-resolution patches (VI-Ultrawide) automatically; uw-options.ini is not used with them.',
  frame_rate: 'Target frame-rate cap. Leave Auto or pick 60 for smooth pacing.',
  upscaler: 'Render with DLSS, FSR, XeSS, or Allan Native-FG (zero AI upscaler + FXAA/Lanczos-2 while keeping Frame Generation active).',
  upscaler_mode: 'Higher quality renders more native pixels; Performance gives more FPS. Near-Native (92%) and Ultra+ (85%) work on Series S too; Native / DLAA (100%) is Series X only.',
  ray_reconstruction: 'Replaces built-in spatial RT denoisers with NVIDIA DLSS Ray Reconstruction. Requires nvngx_dlssd.dll in Runtimes.',
  upscaler_sharpening: 'Post-upscale clarity strength (HDR-safe RCAS, CAS, or Depth-Protected Allan Clarity for DLSS/Native-FG; built-in RCAS for FSR).',
  upscaler_sharpener: 'Clarity filter: RCAS prevents halos & damps grain; CAS boosts micro-contrast; Allan Clarity adds depth-protected HDR local contrast with zero sky/fog noise.',
  frame_generation: 'Inserts generated frames between rendered frames for smoother motion (FSR is 2×; XeSS is 2× on NVIDIA/AMD and up to 4× on Intel Arc).',
  frame_generator: 'DLSS uses NVIDIA Streamline (2×–4×); FSR works on any GPU (2×); XeSS runs at 2× on NVIDIA/AMD and 2×–4× on Intel Arc.',
  reflex: 'Reduces input latency, especially helpful with DLSS Frame Generation.',
  texture_detail: 'Lowering texture detail saves VRAM on 8 GB GPUs.',
  motion_blur: 'Camera and object motion blur.',
  depth_of_field: 'Experimental. Off keeps distant scenes and backgrounds sharp (applies on next launch).',
  vignette: 'Experimental. Off removes corner darkening; uses translated composite shader on next launch.',
  aim_vignette: 'Experimental (build 1.0.2.1). Off removes extra dark vignette when aiming or driving fast.',
  dark_edges: 'Experimental (partial). Off removes dark top/bottom/side screen gradients; re-enable if blocky artifacts appear.',
  heat_haze: 'Experimental. Off skips heat shimmer distortion in early composite & scattering while keeping sky/atmosphere intact.',
  draw_scale: 'How far objects and grass are drawn. Below 100% cuts CPU draw calls in the city; changes apply live.',
  crowd_density: 'How many pedestrians spawn. Lower cuts CPU AI and draw load; changes apply live.',
  traffic_density: 'How many road and parked vehicles spawn. Lower cuts CPU simulation and draw load; changes apply live.',
  gamma: 'Live GPU display brightness curve. 15 (Auto) is neutral 2.40γ; higher brightens, lower darkens.',
  shadow_lift: 'Lifts crushed dark shadows on the 3D scene without washing out highlights or HUD.',
  fov_third_on_foot: 'Horizontal 16:9 field of view in third person on foot (80° to 120°; default ~79°).',
  fov_third_vehicle: 'Horizontal 16:9 field of view in third person in vehicles (80° to 120°).',
  fov_first_on_foot: 'Horizontal 16:9 field of view in first person on foot (80° to 120°).',
  fov_first_vehicle: 'Horizontal 16:9 field of view in first person in vehicles (80° to 120°).',
}

export interface SegmentedOption {
  value: string
  label: string
  matches?: string[]
  disabled?: boolean
  title?: string
}

export const segmentedTitleControls: Record<string, SegmentedOption[]> = {
  display_mode: [
    { value: 'default', label: 'Borderless', matches: ['default', 'borderless'] },
    { value: 'windowed', label: 'Windowed' },
  ],
  hdr: [
    { value: 'default', label: 'Off', matches: ['default', 'off'] },
    { value: 'on', label: 'On' },
  ],
  frame_rate: [
    { value: 'default', label: 'Auto' },
    { value: '15', label: '15' },
    { value: '20', label: '20' },
    { value: '30', label: '30' },
    { value: '40', label: '40' },
    { value: '60', label: '60' },
  ],
  upscaler: [
    { value: 'default', label: 'Auto' },
    { value: 'off', label: 'Off' },
    { value: 'dlss', label: 'DLSS' },
    { value: 'fsr', label: 'FSR' },
    { value: 'xess', label: 'XeSS' },
    { value: 'native', label: 'Native-FG' },
  ],
  ray_reconstruction: [
    { value: 'off', label: 'Off', matches: ['default', 'off'] },
    { value: 'on', label: 'On' },
  ],
  upscaler_sharpener: [
    { value: 'default', label: 'RCAS', matches: ['default', 'rcas'] },
    { value: 'cas', label: 'CAS' },
    { value: 'clarity', label: 'Allan Clarity' },
  ],
  frame_generation: [
    { value: 'default', label: 'Off', matches: ['default', 'off'] },
    { value: '2x', label: '2×' },
    { value: '3x', label: '3×' },
    { value: '4x', label: '4×' },
  ],
  frame_generator: [
    { value: 'default', label: 'Auto' },
    { value: 'dlss', label: 'DLSS' },
    { value: 'fsr', label: 'FSR' },
    { value: 'xess', label: 'XeSS' },
  ],
  reflex: [
    { value: 'default', label: 'Auto' },
    { value: 'off', label: 'Off' },
    { value: 'on', label: 'On' },
    { value: 'boost', label: 'Boost' },
  ],
  texture_detail: [
    { value: 'default', label: 'Full', matches: ['default', 'full'] },
    { value: '1 level down', label: '−1 Level' },
    { value: '2 levels down', label: '−2 Levels' },
  ],
  taa: [
    { value: 'default', label: 'Auto' },
    { value: '0', label: 'Off (0)' },
    { value: '1', label: '1' },
    { value: '2', label: '2' },
  ],
  motion_blur: [
    { value: 'default', label: 'Auto' },
    { value: 'off', label: 'Off' },
    { value: 'on', label: 'On' },
  ],
}

export function isBinarySwitchDef(def: Definition): boolean {
  return def.choices.length === 2 && def.choices[0] === 'off' && def.choices[1] === 'on'
}

export function advancedGroup({ key }: Definition): string {
  if (key.includes('shadow') || key.startsWith('rt_') || key === 'bvh_quality') return 'Shadows & Ray Tracing'
  if (
    /(lighting|illumination|transmission|subsurface|volumetrics|lens_flares|timecycle)/.test(key) &&
    !key.startsWith('water_')
  ) {
    return 'Lighting & Global Illumination'
  }
  if (/(water|mirror|reflection|ssro)/.test(key)) return 'Water & Reflections'
  if (key.startsWith('vehicle_') || key.startsWith('ped_')) return 'World, Vehicles & Peds'
  if (/(lod|texture|tex_|mip|cull|imposter)/.test(key) && !key.startsWith('weapon_')) return 'LOD & Streaming'
  return 'World, Vehicles & Peds'
}

export const advancedGroups = [
  'Shadows & Ray Tracing',
  'Lighting & Global Illumination',
  'Water & Reflections',
  'LOD & Streaming',
  'World, Vehicles & Peds',
]

export const runtimeHighlights: Record<string, string> = {
  agility: 'Core D3D12 (SM 6.10)',
  dxc: 'SM 6.10 / LinAlg Shader Compiler',
  sdl: 'Window & Input',
  dlss: 'RTX Upscaling',
  'dlss-rr': 'RTX Ray Reconstruction',
  'dlss-int8': 'RTX 20/30 INT8 Acceleration',
  fsr: 'Universal FSR',
  xess: 'Intel XeSS SR + FG',
  streamline: 'DLSS Frame Gen + Reflex',
  mfg: 'RTX 20/30/40 DLSS FG Unlocker',
}

export type ImpactTarget = 'GPU' | 'CPU' | 'VRAM' | 'RAM'

export interface SettingImpact {
  target: ImpactTarget
  /** 'pos' = green (saves load / frees memory / boosts FPS), 'neg' = red (heavier load / memory cost). */
  effect: 'pos' | 'neg'
  /** false when the option is currently off/default and shown as a muted preview of enabling/tuning it. */
  active: boolean
  tip: string
}

const pos = (target: ImpactTarget, tip: string, active = true): SettingImpact => ({
  target,
  effect: 'pos',
  active,
  tip,
})

const neg = (target: ImpactTarget, tip: string, active = true): SettingImpact => ({
  target,
  effect: 'neg',
  active,
  tip,
})

/**
 * Value-aware hardware impact badges for each launcher and title setting.
 * Green (`+GPU`, `+CPU`, `+VRAM`, `+RAM`) = positive (reduces load / boosts FPS / frees memory).
 * Red (`−GPU`, `−CPU`, `−VRAM`, `−RAM`) = negative (heavier load or higher memory consumption).
 */
export function getSettingImpacts(key: string, rawValue: unknown): SettingImpact[] {
  const s = typeof rawValue === 'string' ? rawValue.trim().toLowerCase() : ''
  const on = rawValue === true || s === 'on' || s === 'true'
  const off = rawValue === false || s === 'off' || s === 'false'

  switch (key) {
    // ── Display & Output ────────────────────────────────────────────────────
    case 'console':
      if (s === 'series-x') {
        return [
          neg('GPU', 'Series X increases internal target & RT workload'),
          neg('VRAM', 'Series X uses a higher VRAM budget'),
        ]
      }
      if (s === 'bestia-1') {
        return [
          pos('GPU', 'Hardware RT + DLSS Ray Reconstruction + IR Spatial Denoiser Bypass + Edge-Locked VRS'),
          pos('VRAM', 'Lean Series S footprint with Far-TLAS skip'),
        ]
      }
      if (s === 'bestia-2') {
        return [
          pos('GPU', 'Hybrid Zero-RT 2.0 (Radiance Cascades v2 + Glossy SSR + Contact Shadows) for +18–25 base FPS'),
          pos('VRAM', 'Skips RT BVH builds (~300–600 MB VRAM saved)'),
        ]
      }
      if (s === 'bestia-3') {
        return [
          pos('GPU', 'Max FPS Overdrive: Hybrid Zero-RT 2.0 + 32-bit HDR + Half-Rate Volumetrics + City Governor'),
          pos('VRAM', 'Lowest VRAM & memory bandwidth footprint for heavy Downtown traffic'),
        ]
      }
      if (s === 'series-s-bandaid') {
        return [
          pos('CPU', 'Optimizes CPU thread topology on mid-range CPUs'),
          pos('GPU', 'Lean Series S render targets boost FPS'),
          pos('VRAM', 'Lower Series S VRAM footprint'),
        ]
      }
      if (s === 'series-s-1660') {
        return [
          pos('GPU', 'Lean Series S + RT Off maximizes GPU FPS'),
          pos('VRAM', 'Saves RT BVH & render-target VRAM'),
        ]
      }
      return [
        pos('GPU', 'Lean Series S render targets boost GPU FPS'),
        pos('VRAM', 'Lower Series S VRAM footprint (ideal for 8 GB GPUs)'),
      ]

    case 'display_mode':
      return s === 'windowed'
        ? [neg('GPU', 'Windowed mode adds DWM composition overhead vs Borderless Direct Flip')]
        : [pos('GPU', 'Borderless Direct Flip avoids extra desktop copy overhead')]

    case 'resolution': {
      const m = /^(\d+)[xX](\d+)$/.exec(s)
      if (!m) {
        return [neg('GPU', 'Higher display resolution increases GPU & VRAM cost', false)]
      }
      const pixels = Number(m[1]) * Number(m[2])
      if (pixels >= 3_800_000) {
        return [
          neg('GPU', 'High pixel count (4K / UWQHD / DQHD) demands heavy GPU fillrate'),
          neg('VRAM', 'Large output & G-Buffer render targets use extra VRAM'),
        ]
      }
      if (pixels >= 2_600_000) {
        return [
          neg('GPU', 'Higher pixel count than 1080p increases GPU load'),
          neg('VRAM', 'Larger render targets increase VRAM footprint'),
        ]
      }
      if (pixels <= 1_850_000) {
        return [
          pos('GPU', 'Reduced pixel count boosts GPU FPS'),
          pos('VRAM', 'Smaller framebuffers use less VRAM'),
        ]
      }
      return [pos('GPU', 'Standard 1080p class load — balanced GPU performance')]
    }

    case 'ultrawide':
      return [
        neg('GPU', on ? 'Wider 21:9 / 32:9 viewport renders ~33–100% more pixels' : 'When enabled: wider aspect renders more pixels', on),
        neg('CPU', on ? 'Wider frustum submits more visible draw calls' : 'When enabled: wider frustum submits more draw calls', on),
      ]

    case 'hdr':
      return [
        neg('GPU', on ? 'HDR10 PQ pipeline adds minor GPU bandwidth cost' : 'When enabled: minor HDR10 output bandwidth cost', on),
        neg('VRAM', on ? 'Higher-precision HDR swapchain uses slightly more VRAM' : 'When enabled: slightly larger HDR swapchain', on),
      ]

    case 'allowTearing':
      return [pos('GPU', on ? 'Lower present latency & smoother VRR pacing' : 'When enabled: lowers present latency on VRR displays', on)]

    case 'vsync':
      return [neg('GPU', on ? 'Locks presents to refresh intervals; caps unlocked FPS' : 'When enabled: locks output to refresh intervals', on)]

    case 'frame_rate': {
      const cap = Number.parseInt(s, 10)
      if (Number.isFinite(cap) && cap > 0 && cap <= 40) {
        return [
          pos('GPU', `Caps GPU work at ${cap} FPS for steadier pacing and lower thermals`),
          pos('CPU', `Caps CPU frame submission at ${cap} FPS`),
        ]
      }
      return [pos('GPU', 'Set a 30–40 FPS cap to stabilize frame pacing under heavy load', false)]
    }

    case 'fov_third_on_foot':
    case 'fov_third_vehicle':
    case 'fov_first_on_foot':
    case 'fov_first_vehicle': {
      const fov = Number.parseFloat(s)
      if (Number.isFinite(fov) && fov >= 90) {
        return [
          neg('GPU', `Wide ${fov}° FOV renders more scene geometry`),
          neg('CPU', `Wide ${fov}° FOV increases visible draw calls`),
        ]
      }
      return [neg('GPU', 'Higher FOV renders more objects on screen', false)]
    }

    // ── Allan GPU & Big-City Boosters ───────────────────────────────────────
    case 'cityGovernor': {
      const active = s === 'auto' || s === 'city'
      return [pos('GPU', active ? 'Dynamically trims Downtown GPU spikes with zero resolution drop' : 'When enabled: dynamically trims city GPU spikes', active)]
    }

    case 'vrsMode': {
      const active = Boolean(s) && s !== 'off'
      return [pos('GPU', active ? 'Hardware VRS Tier 2 reduces pixel shading work on flat/peripheral tiles' : 'When enabled: cuts GPU pixel shading cost via Tier-2 VRS', active)]
    }

    case 'rtHalfRate': {
      const active = Boolean(s) && s !== 'off'
      return [pos('GPU', active ? 'Reduces per-frame ray-traced probe work for higher GPU FPS' : 'When enabled: cuts per-frame RTGI probe GPU cost', active)]
    }

    case 'rtSkipFar':
      return [
        pos('GPU', on ? 'Skips 4–10 km far-field RT traces and far-TLAS GPU rebuilds' : 'When enabled: skips far-field RT traces & TLAS GPU builds', on),
        pos('CPU', on ? 'Skips far-TLAS instance packing on the CPU' : 'When enabled: saves far-TLAS CPU packing work', on),
      ]

    case 'maxAnisotropy': {
      const active = s === '8' || s === '4'
      return [pos('GPU', active ? `Capping anisotropy to ${s}× cuts city road/building TMU bandwidth ~25–40%` : 'When set to 8× or 4×: cuts GPU texture bandwidth ~25–40%', active)]
    }

    case 'rtMaxDist': {
      const active = s === '100' || s === '75' || s === '50'
      return [
        pos('GPU', active ? `Culls distant RT props past ${s} m to speed up BVH traversal` : 'When enabled: culls distant props from GPU ray traversal', active),
        pos('CPU', active ? 'Fewer TLAS instances packed per frame' : 'When enabled: fewer TLAS instances packed on CPU', active),
      ]
    }

    case 'rtFoliage': {
      const active = s === 'opaque' || s === 'cull'
      return [pos('GPU', active ? 'Avoids expensive foliage Any-Hit shaders inside RT Cores' : 'When enabled: cuts foliage RT shading cost in trees/city parks', active)]
    }

    // ── VRAM & Memory ───────────────────────────────────────────────────────
    case 'texture_detail':
      if (s === '1 level down' || s === '2 levels down') {
        return [
          pos('VRAM', 'Drops top texture mip level(s) for major VRAM savings'),
          pos('GPU', 'Reduces texture sampling bandwidth'),
        ]
      }
      return [neg('VRAM', 'Full-resolution textures use maximum VRAM (heavy on 8 GB GPUs)')]

    case 'vramGuard': {
      const active = s === 'balanced' || s === 'aggressive'
      return [
        pos('VRAM', active ? 'Caps card budget, shrinks texture heaps & auto-clamps mips' : 'When enabled: prevents VRAM overflow on 8 GB GPUs', active),
        pos('GPU', active ? 'Prevents PCIe VRAM spill stutters' : 'When enabled: avoids VRAM spill frametime spikes', active),
      ]
    }

    case 'offloadColdL0':
      return [
        pos('VRAM', on ? 'Demotes cold static buffers to RAM above 85% VRAM' : 'When enabled: frees VRAM by demoting cold assets', on),
        neg('RAM', on ? 'Uses extra system RAM to hold offloaded cold assets' : 'When enabled: uses more system RAM', on),
      ]

    case 'prioritizeRam':
      return [
        pos('CPU', on ? 'Cuts disk pagefile stalls during world streaming' : 'When enabled: reduces pagefile streaming hitches', on),
        neg('RAM', on ? 'Keeps more game memory & shader cache resident in physical RAM' : 'When enabled: uses more physical RAM (16+ GB recommended)', on),
      ]

    // ── World & Performance ─────────────────────────────────────────────────
    case 'foliagePreset': {
      const active = s === 'balanced' || s === 'performance'
      return [pos('GPU', active ? 'Reduces heavy foliage alpha-shadow GPU cost & FG flicker' : 'When enabled: cuts foliage shadow GPU load', active)]
    }

    case 'draw_scale': {
      const pct = Number.parseFloat(s)
      if (Number.isFinite(pct) && pct < 100) {
        return [
          pos('CPU', `${pct}% draw scale reduces city draw calls on CPU`),
          pos('GPU', `${pct}% draw scale cuts distant geometry & shadow cost`),
        ]
      }
      if (Number.isFinite(pct) && pct > 100) {
        return [
          neg('CPU', `${pct}% draw scale submits extra draw calls on CPU`),
          neg('GPU', `${pct}% draw scale renders more distant geometry`),
        ]
      }
      return [
        pos('CPU', 'Lower below 100% to cut city CPU draw calls', false),
        pos('GPU', 'Lower below 100% to cut distant GPU load', false),
      ]
    }

    case 'crowd_density': {
      const pct = Number.parseFloat(s)
      if (Number.isFinite(pct) && pct < 100) {
        return [
          pos('CPU', `${pct}% crowd density cuts pedestrian AI & animation CPU load`),
          pos('GPU', `${pct}% crowd density cuts skinned character draws`),
        ]
      }
      if (Number.isFinite(pct) && pct > 100) {
        return [
          neg('CPU', `${pct}% crowd density increases pedestrian CPU load`),
          neg('GPU', `${pct}% crowd density renders more characters`),
        ]
      }
      return [pos('CPU', 'Lower below 100% to reduce dense city CPU load', false)]
    }

    case 'traffic_density': {
      const pct = Number.parseFloat(s)
      if (Number.isFinite(pct) && pct < 100) {
        return [
          pos('CPU', `${pct}% traffic cuts vehicle simulation & draw calls`),
          pos('GPU', `${pct}% traffic cuts reflective vehicle draws`),
        ]
      }
      if (Number.isFinite(pct) && pct > 100) {
        return [
          neg('CPU', `${pct}% traffic increases vehicle CPU simulation`),
          neg('GPU', `${pct}% traffic renders more reflective vehicles`),
        ]
      }
      return [
        pos('CPU', 'Lower below 100% to cut traffic CPU simulation', false),
        pos('GPU', 'Lower below 100% to cut reflective vehicle GPU load', false),
      ]
    }

    // ── Post-Processing ─────────────────────────────────────────────────────
    case 'motion_blur':
    case 'depth_of_field':
    case 'heat_haze':
    case 'vignette':
    case 'aim_vignette':
    case 'dark_edges':
      if (off) return [pos('GPU', 'Skipping this screen-space post-FX pass saves GPU time')]
      if (on) return [neg('GPU', 'Adds a screen-space post-processing shader pass')]
      return [pos('GPU', 'Turn Off to skip this post-FX pass and save slight GPU time', false)]

    // ── Experimental GPU & RT ───────────────────────────────────────────────
    case 'rtBypass': {
      const active =
        s === 'hemispheric' ||
        s === 'radiance_cascades' ||
        s === 'hybrid_zero_rt' ||
        s === 'hybrid_rt_shadows'
      return [
        pos(
          'GPU',
          s === 'hybrid_zero_rt'
            ? 'Hybrid Zero-RT 2.0: replaces heavy RTGI/Reflections/Shadows with RC v2 + Glossy SSR + Contact Shadows (+18–25 base FPS)'
            : s === 'hybrid_rt_shadows'
              ? 'Hybrid RT Shadows: keeps Near RT Sun Shadows while replacing RTGI & Reflections with RC v2 + SSR'
              : active
                ? 'Replaces heavy hardware RTGI dispatches with lightweight GI'
                : 'When enabled: major GPU FPS gain by bypassing hardware RTGI',
          active,
        ),
        pos('VRAM', active ? 'Reduces RT denoiser VRAM footprint' : 'When enabled: lowers RT buffer VRAM usage', active),
      ]
    }

    case 'rrRtBlend': {
      const active = s === 'raw' || s === '0.5'
      return [
        pos(
          'GPU',
          s === 'raw'
            ? 'Skips redundant spatial RT reflection blur loop when DLSS Ray Reconstruction is ON (-3 to -5 ms)'
            : s === '0.5'
              ? 'Caps temporal reflection history for cleaner DLSS Ray Reconstruction'
              : 'When enabled with DLSS RR: bypasses redundant game spatial RT denoiser',
          active,
        ),
      ]
    }

    case 'skipRtBuild':
      return [
        pos('GPU', on ? 'Skips per-frame BVH/TLAS GPU rebuilds' : 'When enabled: skips per-frame RT BVH GPU builds', on),
        pos('CPU', on ? 'Skips per-frame RT instance construction' : 'When enabled: saves RT BVH CPU work', on),
        pos('VRAM', on ? 'Shrinks RT acceleration pool (~300–600 MB saved)' : 'When enabled: saves ~300–600 MB RT pool VRAM', on),
      ]

    case 'downgradeFp16Rt':
      return [
        pos('GPU', on ? 'Halves HDR render-target memory bandwidth (32-bit vs 64-bit)' : 'When enabled: halves HDR render-target GPU bandwidth', on),
        pos('VRAM', on ? 'Cuts HDR target VRAM in half (R11G11B10F)' : 'When enabled: halves HDR render-target VRAM', on),
      ]

    case 'asyncCompute':
      return [
        pos('GPU', on ? 'Routes compute onto a dedicated D3D12 async compute queue' : 'When enabled: overlaps compute & graphics work on GPU', on),
        neg('CPU', on ? 'Locks subrender workers to 5' : 'When enabled: caps subrender workers at 5', on),
      ]

    case 'neuralDenoiser':
      return [pos('GPU', on ? 'Offloads RT denoising to retail SM 6.10 FP16/INT8 Tensor Cores' : 'When enabled: accelerates RT denoising on SM 6.10 Tensor Cores', on)]

    case 'neuralRadianceCache':
      return [
        pos('GPU', on ? 'Multi-bounce temporal GI cache (SM 6.10 FP16 Tensor Cores or compute fallback)' : 'When enabled: adds multi-bounce indirect lighting inside Hybrid Zero-RT 2.0', on),
        neg('VRAM', on ? 'Adds two half-res RGBA16F cache targets (~8–12 MB)' : 'Minimal (~8–12 MB VRAM)', on),
      ]

    case 'framePacing': {
      const active = s === 'stepped'
      return [pos('GPU', active ? 'Smooths frametime cadence steps to reduce micro-stutter' : 'When enabled: smooths frametime cadence', active)]
    }

    // ── Upscaling & Frame Gen ───────────────────────────────────────────────
    case 'upscaler':
      if (off) {
        return [
          neg('GPU', 'Native rendering without upscaling is very GPU-heavy'),
          neg('VRAM', 'Full-resolution internal buffers increase VRAM use'),
        ]
      }
      return [
        pos('GPU', 'Internal resolution scaling delivers major GPU FPS gains'),
        pos('VRAM', 'Smaller internal G-Buffer reduces VRAM pressure'),
      ]

    case 'upscaler_mode':
      if (s === 'native') {
        return [
          neg('GPU', '100% native pixels (DLAA) — heaviest GPU load'),
          neg('VRAM', 'Full-resolution targets use maximum VRAM'),
        ]
      }
      if (s === 'ultra quality') {
        return [neg('GPU', '77% render scale — higher GPU cost than Quality')]
      }
      if (s === 'balanced' || s === 'performance' || s === 'ultra performance') {
        return [
          pos('GPU', 'Lower internal render scale gives big GPU FPS boost'),
          pos('VRAM', 'Smaller internal render targets free VRAM'),
        ]
      }
      return [pos('GPU', 'Renders below output size for strong GPU FPS gain')]

    case 'ray_reconstruction':
      return on
        ? [
            neg('GPU', 'DLSS Ray Reconstruction is heavier on GPU than stock spatial denoisers'),
            neg('VRAM', 'Allocates extra DLSS-RR neural denoiser buffers in VRAM'),
          ]
        : [
            pos('GPU', 'Stock spatial denoiser uses less GPU compute than DLSS-RR'),
            pos('VRAM', 'Avoids extra DLSS-RR VRAM overhead'),
          ]

    case 'frame_generation': {
      const active = s === '2x' || s === '3x' || s === '4x'
      return [
        pos('GPU', active ? `${s.toUpperCase()} Frame Generation multiplies smooth display FPS` : 'When enabled: multiplies display FPS via generated frames', active),
        neg('VRAM', active ? 'Frame Generation allocates optical-flow & history buffers in VRAM' : 'When enabled: uses extra VRAM for FG buffers', active),
      ]
    }

    case 'useMfgUnlocker':
      return [
        pos('GPU', on ? 'Unlocks native DLSS Frame Generation (2×–4×) on RTX 20/30/40' : 'When enabled: unlocks DLSS FG on RTX 20/30/40', on),
        neg('VRAM', on ? 'Streamline DLSS FG uses additional VRAM buffers' : 'When enabled: DLSS FG uses additional VRAM', on),
      ]

    case 'reflex':
      return off
        ? [neg('CPU', 'Reflex Off allows deeper render queue and higher input latency')]
        : [pos('CPU', 'Keeps CPU-to-GPU render queue tight for lower latency')]

    case 'xessFrameGeneration': {
      const active = s === '2x' || s === '3x' || s === '4x'
      return [
        pos('GPU', active ? 'Multiplies display FPS via Intel XeSS Frame Generation' : 'When enabled: multiplies FPS via Intel XeSS FG', active),
        neg('VRAM', active ? 'Allocates XeSS FG frame buffers in VRAM' : 'When enabled: uses extra VRAM for XeSS FG', active),
      ]
    }

    case 'xessTarget30Fps':
      return [pos('GPU', on ? 'Locks XeSS FG output to steady 30 FPS console pacing' : 'When enabled: stabilizes XeSS FG at 30 FPS', on)]

    case 'anrFrameGeneration': {
      const active = s === '2x' || s === '3x' || s === '4x'
      return [
        pos('GPU', active ? 'Neural ANR Frame Generation multiplies display FPS' : 'When enabled: multiplies FPS via Apex ANR FG', active),
        pos('VRAM', active ? 'Uses ~50% less VRAM than DLSS FG' : 'When enabled: ~50% lower VRAM footprint than DLSS FG', active),
      ]
    }

    case 'dlssInt8': {
      const active = Boolean(s) && s !== 'off'
      return [pos('GPU', active ? 'Accelerates DLSS kernels via INT8 Tensor Cores on RTX 20/30' : 'When enabled: speeds up DLSS Tensor Core work on RTX 20/30', active)]
    }

    // ── Game, Launcher & Advanced ───────────────────────────────────────────
    case 'autoMinimize':
      return [pos('GPU', on ? 'Avoids background launcher & Instant Replay GPU overhead' : 'When enabled: reduces background launcher GPU overhead', on)]

    case 'igpuOffload':
      return [
        pos('GPU', on ? 'Moves launcher WebView2 off your discrete GPU onto the iGPU' : 'When enabled: keeps discrete GPU free of launcher UI work', on),
        pos('VRAM', on ? 'Frees discrete GPU VRAM used by the launcher UI' : 'When enabled: frees dGPU VRAM used by the launcher', on),
      ]

    case 'lazyPipelines':
      return [
        neg('CPU', on ? 'Compiles pipelines on-demand, causing 2–8 s gameplay freezes' : 'When enabled: causes mid-game shader/PSO compile stutters', on),
        pos('RAM', on ? 'Skips upfront pipeline pre-warming' : 'When enabled: uses less upfront PSO compile memory', on),
      ]

    case 'subrenderWorkers': {
      const n = typeof rawValue === 'number' ? rawValue : Number.parseInt(s, 10)
      if (Number.isFinite(n) && n >= 7) {
        return [
          pos('CPU', `${n} worker threads parallelize draw-call recording across CPU cores`),
          neg('RAM', 'Extra command-recording threads use slightly more RAM'),
        ]
      }
      return [pos('CPU', 'Raise to 6–8 on 6+ core CPUs to parallelize draw submission', false)]
    }

    case 'mipBias': {
      const num = typeof rawValue === 'number' ? rawValue : Number.parseFloat(s)
      if (Number.isFinite(num) && num < -0.05) {
        return [neg('GPU', 'Negative mip bias samples higher-res mips (slightly more GPU bandwidth)')]
      }
      if (Number.isFinite(num) && num > 0.05) {
        return [pos('GPU', 'Positive mip bias samples softer mips to save GPU bandwidth')]
      }
      return []
    }

    case 'streamBudget':
    case 'cardBudget': {
      const set = rawValue != null && s !== '' && s !== 'default'
      return [pos('VRAM', set ? 'Caps GPU/streaming allocation budget to prevent overflow' : 'Set a manual cap to constrain VRAM usage', set)]
    }

    case 'keptMipsMb': {
      const mb = typeof rawValue === 'number' ? rawValue : Number.parseFloat(s)
      if (Number.isFinite(mb) && mb > 512) {
        return [
          pos('CPU', 'Higher mip cache reduces repeated texture streaming uploads'),
          neg('VRAM', `Keeps up to ${mb} MiB of streamed mips resident in VRAM`),
        ]
      }
      if (Number.isFinite(mb) && mb > 0 && mb <= 256) {
        return [pos('VRAM', `Tight ${mb} MiB mip retention cap frees VRAM on 8 GB GPUs`)]
      }
      return [neg('VRAM', 'Raising above Auto keeps more mips in VRAM (best on 16+ GB GPUs)', false)]
    }

    case 'dstorageCacheGb':
      return [pos('CPU', 'Caches decoded DirectStorage assets to cut decompression CPU spikes', rawValue != null && rawValue !== 0)]

    case 'profileGpuPasses':
      return [
        neg(
          'GPU',
          on
            ? 'Captures per-pass D3D12 timestamps for 1 session (auto-resets Off on exit)'
            : 'When enabled: profiles GPU passes for 1 session (~2–4% query overhead)',
          on,
        ),
      ]

    case 'taa':
      if (s === '0') return [pos('GPU', 'Disabling TAA skips the temporal AA pass')]
      if (s === '2') return [neg('GPU', 'Higher TAA quality increases GPU post-pass work')]
      return []

    case 'scaling_mode':
      return s && s !== 'default'
        ? [pos('GPU', 'Render scaling adjusts internal GPU pixel load')]
        : [pos('GPU', 'Controls internal GPU render scale when upscaler is Off', false)]

    default:
      break
  }

  // Rule-based fallback for raw / untested settings.ini keys
  const lowVal = s === 'off' || s === 'low' || s === '0' || s === 'disabled'
  const highVal = s === 'high' || s === 'ultra' || s === 'max' || s === 'on'
  const isDefault = !s || s === 'default' || s === 'medium' || s === '1'

  if (/(shadow|rt_|bvh|lighting|illumination|volumetric|water|reflection|mirror|ssro|msaa|lens_flares|subsurface|transmission|bloom|fog|decoration_resolution)/.test(key)) {
    if (lowVal) return [pos('GPU', 'Lower quality reduces GPU shading / ray-tracing cost')]
    if (highVal) {
      const out = [neg('GPU', 'Higher quality increases GPU shading / RT cost')]
      if (/(rt_|bvh|shadow|reflection|water)/.test(key)) {
        out.push(neg('VRAM', 'Higher RT / shadow / reflection buffers use more VRAM'))
      }
      return out
    }
    if (isDefault) return [neg('GPU', 'Lowering saves GPU FPS; raising increases GPU load', false)]
  }

  if (/(texture|tex_|mip|stream|cache|pool)/.test(key)) {
    if (lowVal) return [pos('VRAM', 'Lower detail saves VRAM')]
    if (highVal) return [neg('VRAM', 'Higher detail uses more VRAM')]
    if (isDefault) return [neg('VRAM', 'Lowering saves VRAM; raising uses more VRAM', false)]
  }

  if (/(ped|vehicle|crowd|traffic|cull|imposter|lod|distance|draw|count|density|grass|foliage)/.test(key)) {
    if (lowVal) {
      return [
        pos('CPU', 'Lower world detail reduces CPU simulation & draw calls'),
        pos('GPU', 'Lower world detail reduces rendered geometry'),
      ]
    }
    if (highVal) {
      return [
        neg('CPU', 'Higher world detail increases CPU simulation & draw calls'),
        neg('GPU', 'Higher world detail increases rendered geometry'),
      ]
    }
    if (isDefault) {
      return [
        neg('CPU', 'Lowering cuts CPU draw calls; raising increases CPU load', false),
        neg('GPU', 'Lowering cuts GPU geometry; raising increases GPU load', false),
      ]
    }
  }

  return []
}

/* Crisp 1.5px stroke monochrome SVG icons (100% inline, CSP 'self' compliant) */
export const icons = {
  setup: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 1.8 13.2 4v3.6c0 3.1-2.2 5.6-5.2 6.6-3-1-5.2-3.5-5.2-6.6V4L8 1.8Z"/><path d="m5.6 8 1.7 1.7 3.2-3.4"/></svg>`,
  play: `<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><path d="M4.2 2.8a.6.6 0 0 1 .9-.52l8.1 4.8a.6.6 0 0 1 0 1.04l-8.1 4.8a.6.6 0 0 1-.9-.52V2.8Z"/></svg>`,
  stop: `<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><rect x="3.5" y="3.5" width="9" height="9" rx="1.2"/></svg>`,
  shaders: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 2.2 13.5 5.4v5.2L8 13.8 2.5 10.6V5.4L8 2.2Z"/><path d="M2.5 5.4 8 8.6l5.5-3.2M8 8.6v5.2"/></svg>`,
  settings: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true"><path d="M2.5 4.2h11M2.5 8h11M2.5 11.8h11"/><circle cx="5.5" cy="4.2" r="1.6" fill="currentColor"/><circle cx="10.5" cy="8" r="1.6" fill="currentColor"/><circle cx="6.8" cy="11.8" r="1.6" fill="currentColor"/></svg>`,
  externalFg: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="2" y="3" width="8.5" height="6.5" rx="1.2"/><path d="M5.5 12.5H13a1 1 0 0 0 1-1V6.5"/><path d="M8.8 1.8 7 5h2.2l-1.4 2.8"/></svg>`,
  mods: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 2.2 13 5v6l-5 2.8L3 11V5l5-2.8Z"/><path d="M8 8v5.8M13 5 8 8 3 5"/><circle cx="8" cy="5.1" r=".7" fill="currentColor" stroke="none"/></svg>`,
  runtimes: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 2 13.5 5 8 8 2.5 5 8 2Z"/><path d="M2.5 8 8 11l5.5-3"/><path d="M2.5 11 8 14l5.5-3"/></svg>`,
  console: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="2" y="2.5" width="12" height="11" rx="1.8"/><path d="M4.8 6.4 7 8.4l-2.2 2M8.4 10.4h2.8"/></svg>`,
  search: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" aria-hidden="true"><circle cx="7.2" cy="7.2" r="4.5"/><path d="m10.8 10.8 2.8 2.8"/></svg>`,
  revert: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 5.5H10a3.5 3.5 0 1 1 0 7H6.5"/><path d="M6.2 3.2 3.8 5.5l2.4 2.3"/></svg>`,
  folder: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2 4.2A1.2 1.2 0 0 1 3.2 3h3l1.3 1.5h5.3A1.2 1.2 0 0 1 14 5.7v6.1a1.2 1.2 0 0 1-1.2 1.2H3.2A1.2 1.2 0 0 1 2 11.8V4.2Z"/></svg>`,
  copy: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="5.5" y="5.5" width="8" height="8" rx="1.2"/><path d="M10.5 5.5V3.7A1.2 1.2 0 0 0 9.3 2.5H3.7a1.2 1.2 0 0 0-1.2 1.2v5.6a1.2 1.2 0 0 0 1.2 1.2h1.8"/></svg>`,
  check: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m3.5 8.4 3 3 6-6.4"/></svg>`,
  shieldCheck: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 2 13 4v4c0 3.1-2.1 5.1-5 6-2.9-.9-5-2.9-5-6V4l5-2Z"/><path d="m5.8 8.1 1.5 1.5 3.1-3.3"/></svg>`,
  chevron: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m4.5 6.2 3.5 3.6 3.5-3.6"/></svg>`,
  close: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true"><path d="m4.2 4.2 7.6 7.6M11.8 4.2l-7.6 7.6"/></svg>`,
  spark: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 2.2v11.6M2.2 8h11.6M4.2 4.2l7.6 7.6M11.8 4.2l-7.6 7.6"/></svg>`,
  refresh: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M13 8a5 5 0 1 1-1.3-3.4L13 6"/><path d="M13 2.8V6H9.8"/></svg>`,
  download: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 2.5v7.8M5 7.5 8 10.6l3-3.1M3 13h10"/></svg>`,
  upload: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 10.5V2.7M5 5.6 8 2.5l3 3.1M3 13h10"/></svg>`,
  info: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" aria-hidden="true"><circle cx="8" cy="8" r="5.8"/><path d="M8 7.3v3.5"/><circle cx="8" cy="5.1" r=".6" fill="currentColor" stroke="none"/></svg>`,
  exclaim: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true"><circle cx="8" cy="8" r="6"/><path d="M8 4.6v4.1"/><circle cx="8" cy="11.3" r=".75" fill="currentColor" stroke="none"/></svg>`,
  faq: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="8" cy="8" r="6"/><path d="M6.1 6.3a1.9 1.9 0 1 1 2.7 1.7c-.5.24-.8.65-.8 1.2v.4"/><circle cx="8" cy="11.7" r=".65" fill="currentColor" stroke="none"/></svg>`,
  controls: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="1.8" y="4.5" width="12.4" height="7.4" rx="3.2"/><path d="M5.2 6.8v2.8M3.8 8.2h2.8"/><circle cx="10.6" cy="7.4" r=".65" fill="currentColor" stroke="none"/><circle cx="12.1" cy="8.9" r=".65" fill="currentColor" stroke="none"/></svg>`,
  system: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="2.2" y="2.6" width="11.6" height="8" rx="1.4"/><path d="M5.5 13.4h5M8 10.6v2.8"/></svg>`,
  arrowRight: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3.5 8h9M8.8 4.2 12.5 8l-3.7 3.8"/></svg>`,
  winMin: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" aria-hidden="true"><path d="M3.5 8.5h9"/></svg>`,
  winMax: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" aria-hidden="true"><rect x="3.5" y="3.5" width="9" height="9" rx="1"/></svg>`,
  winRestore: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" aria-hidden="true"><rect x="3.2" y="5" width="7.8" height="7.8" rx="1"/><path d="M5.5 5V3.8a1 1 0 0 1 1-1h5.8a1 1 0 0 1 1 1v5.8a1 1 0 0 1-1 1H11"/></svg>`,
  winClose: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" aria-hidden="true"><path d="m4 4 8 8M12 4l-8 8"/></svg>`,
}
