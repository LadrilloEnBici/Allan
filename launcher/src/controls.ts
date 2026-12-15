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
      'Caps effective card budget, shrinks D3D12MA texture blocks (16 MiB) and kept cache, enables dynamic Auto-Mip Clamping, cold shadow demotion to system RAM, and async D3D12MA VRAM defragmentation. Balanced: 6700 MB / auto-mip up to 1. 8 GB XeFG: 6400 MB / auto-mip up to 2.',
    control: 'segmented',
    choices: [
      ['off', 'Off'],
      ['balanced', '8 GB Balanced'],
      ['aggressive', '8 GB XeFG'],
    ],
  },
  {
    key: 'foliagePreset',
    label: 'Trees & Shadows (FG-Friendly)',
    description:
      'Reduces heavy foliage alpha-shadow / RT AnyHit cost and screen-space shadow flicker with XeSS / DLSS Frame Generation. Balanced disables tree tessellation, tinted alpha shadows, and screen-space sun shadows. Performance also sets trees, alpha shadows, grass LOD, imposters, and RT BVH to Low.',
    control: 'segmented',
    choices: [
      ['off', 'Off (Default)'],
      ['balanced', 'Balanced'],
      ['performance', 'Performance (FG)'],
    ],
  },
  {
    key: 'rtMaxDist',
    label: 'RT Distance Culling (TLAS)',
    description:
      'Sets InstanceMask=0 on distant TLAS instances beyond the selected radius around the camera (LARP_RT_MAX_DIST), keeping 100% hardware RT nearby while freeing Turing/8 GB RT Cores from distant trees and buildings (zero shader rebuild).',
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
      'Optimizes ray tracing for dense city trees, palm foliage, and fences (LARP_RT_FOLIAGE, zero shader rebuild). HW Opaque resolves foliage past 6 m in hardware without Any-Hit shaders; City Cull drops distant non-opaque foliage past 12 m from the TLAS while keeping buildings, roads, and cars untouched.',
    control: 'segmented',
    choices: [
      ['off', 'Off'],
      ['opaque', 'HW Opaque (>6 m)'],
      ['cull', 'City Cull (>12 m)'],
    ],
  },
  {
    key: 'rtBypass',
    label: 'RT Bypass',
    description:
      'Hemispheric replaces hashes listed in rt_bypass_hashes.json with lightweight ambient lighting. Radiance Cascades (2.5D) runs 4 native D3D12 GI cascades over the G-Buffer (albedo + oct24 normals + depth + linear HDR) with real color bounce and zero noise, without manual PIX hashes.',
    control: 'segmented',
    choices: [
      ['off', 'Off'],
      ['hemispheric', 'Hemispheric'],
      ['radiance_cascades', 'Radiance Cascades 2.5D'],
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
    label: 'Neural Denoiser (SM 6.10 LinAlg INT8)',
    description:
      'Offloads RT denoising to Tensor Cores using Shader Model 6.10 and dx::linalg INT8 (shaders/replace/neural_denoiser.toml). Automatically falls back to stock SM 6.6 if the GPU or driver lacks SM 6.10 / Cooperative Vectors INT8.',
    control: 'toggle',
  },
  {
    key: 'rtHalfRate',
    label: 'RT Phase Scheduler',
    description:
      'Balances hardware ray tracing evenly across frames (LARP_RT_HALF_RATE, live in F10). Balanced keeps near RT shadows at 100% every frame while alternating RTGI and RT reflections. Staggered alternates RT shadows (even) vs RTGI + reflections (odd) for maximum flat FPS without half-rate stutter.',
    control: 'segmented',
    choices: [
      ['off', 'Full (1×)'],
      ['balanced', 'Balanced'],
      ['staggered', 'Staggered Turbo'],
      ['half', 'Half'],
      ['third', 'Third'],
    ],
  },
  {
    key: 'rtSkipFar',
    label: 'Far-Field TLAS Bypass',
    description:
      'Bypasses verified 4–10 km far-field TLAS slots (scene1/scene2) in RT shadows, ScreenProbes RTGI, and RaytraceVBuffer (LARP_RT_SKIP_FAR=1, live in F10). Keeps all near-field shadows, cars, interiors, and reflections 100% hardware RT while eliminating expensive far-field BVH walks.',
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
      'Adaptive (Tier-2 SRI) builds a per-frame 16×16 shading rate image from HDR luminance contrast + motion vectors across G-Buffer & 3D passes — keeping sharp edges, faces, and UI at 1×1 while shading flat walls, sky, roads, and fast-moving tiles at 2×1 / 1×2 / 2×2 (LARP_VRS_MODE, live in F10).',
    control: 'segmented',
    choices: [
      ['off', 'Off'],
      ['adaptive', 'Adaptive (Tier 2)'],
      ['1x2', '1×2'],
      ['2x2', '2×2'],
    ],
  },
  {
    key: 'offloadColdL0',
    label: 'Offload Cold Assets to RAM (L0)',
    description:
      'Extends VRAM Guard (LARP_OFFLOAD_COLD_L0=1): demotes cold static buffers to system RAM (L0) above 85% VRAM and hints cold streamed textures (non-RT, non-G-Buffer) with minimum residency priority so Windows pages them before active Render Targets.',
    control: 'toggle',
  },
  {
    key: 'prioritizeRam',
    label: 'Prioritize RAM Over Page File',
    description:
      'Hints Windows (LARP_RAM_PRIORITY=1) to keep game memory, Cold L0 textures, and shader caches in physical RAM via normal memory priority and a safe soft working-set floor (leaves at least 4 GiB free for Windows, never hard-locks RAM), and keeps shadow caches warm longer on 16+ GB systems.',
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
    key: 'console',
    label: 'Console Profile',
    description:
      'Series S uses less VRAM and hits higher FPS. 1660 No-RT (S) runs Series S with hardware RT disabled (LARP_RT=off, pairs with RT Bypass). 1660 RT On (S) keeps the same lean Series S profile with hardware RT cleanly enabled (disables conflicting RT Bypass/Skip RT Build). Bandaid CPU (S) enables CPU topology & SMT optimizations. Series X uses higher console presets.',
    control: 'segmented',
    choices: [
      ['series-s', 'Series S'],
      ['series-s-1660', '1660 No-RT (S)'],
      ['series-s-1660-rt', '1660 RT On (S)'],
      ['series-s-bandaid', 'Bandaid CPU (S)'],
      ['series-x', 'Series X'],
    ],
  },
  {
    key: 'saveProfile',
    label: 'Savegame Profile',
    description:
      'Automatically backs up your story saves into save-profiles/<profile>/ beside the launcher before launch and after exit, and auto-restores them if the game save folder is ever reset. Switching profiles safely preserves both slots.',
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

export const settingsTabs: { id: SettingsTab; label: string }[] = [
  { id: 'graphics', label: 'Graphics' },
  { id: 'upscaling', label: 'Upscaling & Frame Gen' },
  { id: 'keybinds', label: 'Keybinds' },
  { id: 'game', label: 'Game & Paths' },
  { id: 'advanced', label: 'Advanced' },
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
    title: 'Allan GPU & Ray Tracing Boosters',
    subtitle: 'Live-switchable in F10 with zero shader rebuild — huge Turing/RTX FPS gains while keeping hardware RT active.',
    keys: ['vrsMode', 'rtHalfRate', 'rtSkipFar', 'rtMaxDist', 'rtFoliage'],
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
      'rtBypassGiIntensity',
      'rtBypassHdrClamp',
      'skipRtBuild',
      'downgradeFp16Rt',
      'asyncCompute',
      'neuralDenoiser',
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
  upscaler: 'Render at a lower internal resolution and reconstruct cleanly with DLSS, FSR, or XeSS.',
  upscaler_mode: 'Higher quality renders more native pixels; Performance gives more FPS. Native / DLAA renders at full resolution for the best image (Series X only, needs the most VRAM).',
  ray_reconstruction: 'Replaces built-in spatial RT denoisers with NVIDIA DLSS Ray Reconstruction (Preset F). Requires nvngx_dlssd.dll in Runtimes.',
  upscaler_sharpening: 'Post-upscale sharpening strength (HDR-safe AMD RCAS/CAS for DLSS, built-in RCAS for FSR).',
  upscaler_sharpener: 'DLSS sharpening filter: RCAS prevents halos and damps RT grain (default); CAS adds extra micro-contrast pop.',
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
  ],
  ray_reconstruction: [
    { value: 'off', label: 'Off', matches: ['default', 'off'] },
    { value: 'on', label: 'On' },
  ],
  upscaler_sharpener: [
    { value: 'default', label: 'RCAS', matches: ['default', 'rcas'] },
    { value: 'cas', label: 'CAS' },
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
  arrowRight: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3.5 8h9M8.8 4.2 12.5 8l-3.7 3.8"/></svg>`,
  winMin: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" aria-hidden="true"><path d="M3.5 8.5h9"/></svg>`,
  winMax: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" aria-hidden="true"><rect x="3.5" y="3.5" width="9" height="9" rx="1"/></svg>`,
  winRestore: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" aria-hidden="true"><rect x="3.2" y="5" width="7.8" height="7.8" rx="1"/><path d="M5.5 5V3.8a1 1 0 0 1 1-1h5.8a1 1 0 0 1 1 1v5.8a1 1 0 0 1-1 1H11"/></svg>`,
  winClose: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" aria-hidden="true"><path d="m4 4 8 8M12 4l-8 8"/></svg>`,
}
