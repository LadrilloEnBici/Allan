export type FaqCategoryId =
  | 'all'
  | 'gpu'
  | 'profiles'
  | 'upscaling'
  | 'rt'
  | 'stutter'
  | 'crashes'
  | 'extras'

export interface FaqCategory {
  id: FaqCategoryId
  label: string
}

export interface FaqAction {
  label: string
  action: 'faq-open-setup' | 'faq-open-runtimes' | 'faq-open-external-fg' | 'faq-open-mods' | 'faq-open-graphics' | 'faq-open-play'
}

export interface FaqEntry {
  id: string
  category: Exclude<FaqCategoryId, 'all'>
  badge?: string
  question: string
  summary: string
  tags: string[]
  paragraphs: string[]
  bullets?: string[]
  tip?: string
  cta?: FaqAction
}

export const FAQ_CATEGORIES: FaqCategory[] = [
  { id: 'all', label: 'All Topics' },
  { id: 'gpu', label: 'By GPU Tier' },
  { id: 'profiles', label: 'Profiles & Bestia' },
  { id: 'upscaling', label: 'Upscaling & FG' },
  { id: 'rt', label: 'Hybrid Zero-RT & RT' },
  { id: 'stutter', label: 'Stutter & City FPS' },
  { id: 'crashes', label: 'Crashes & Fixes' },
  { id: 'extras', label: 'Controls, Saves & Mods' },
]

export const FAQ_ENTRIES: FaqEntry[] = [
  // ── By GPU Tier (GTX 1060 → RTX 5090) ──────────────────────────────────────
  {
    id: 'gpu-gtx-1060-1660',
    category: 'gpu',
    badge: 'Entry / 6 GB',
    question: 'Best setup for GTX 1060 6GB, GTX 1660 / 1660 Super, or RX 580 / 590?',
    summary: 'No hardware ray tracing, 6–8 GB VRAM — maximize stability and base FPS.',
    tags: ['gtx 1060', '1060', '1070', '1080', 'gtx 1660', '1660', '1660 super', '1660 ti', 'rx 580', 'rx 590', '6gb', 'entry', 'low end', 'no rt', 'budget'],
    paragraphs: [
      'Older Pascal / Turing / Polaris cards do not have hardware Ray Tracing cores (or only have 6 GB VRAM), so trying to run full Hardware RT will tank frame rates or crash with Device Removed.',
    ],
    bullets: [
      'Profile: Select 1660 No-RT (maximum compatibility) or Bestia 3 (adds Hybrid Zero-RT 2.0 + Glossy SSR + 32-bit HDR for richer lighting while still skipping heavy hardware RT).',
      'Resolution & Upscaler: Use 1080p (or 900p on GTX 1060) with FSR or Intel XeSS on Balanced or Performance.',
      'Frame Generation: Use FSR Frame Gen (2×) or Intel XeSS FG (2×), or check External FG (Lossless Scaling). Leave DLSS Ray Reconstruction OFF.',
      'Memory: Keep VRAM Guard on Aggressive and ensure Windows Page File + RAM totals 40 GB or more in PC Setup.',
    ],
    tip: 'Always run Prepare Shaders once before launching so your CPU does not compile pipelines mid-drive.',
    cta: { label: 'Open PC Setup', action: 'faq-open-setup' },
  },
  {
    id: 'gpu-8gb-midrange',
    category: 'gpu',
    badge: 'Mid-Range / 8 GB',
    question: 'Best setup for RTX 2060 / 2060 Super, RTX 3060 Ti / 3070, RTX 4060, or RX 6600 / 7600?',
    summary: 'The 8 GB sweet spot: choose between Bestia 1 (RT ON), Bestia 2 (+20 FPS Hybrid), or Bestia 3.',
    tags: ['rtx 2060', '2060', '2060 super', '2070', '2080', '3060', '3060 ti', '3070', '4060', '4060 ti', 'rx 6600', 'rx 6700', 'rx 7600', '8gb', 'midrange', 'turing', 'ampere'],
    paragraphs: [
      '8 GB GPUs — especially Gen-1 RT cards like RTX 2060 / 2060 Super — are usually GPU-bound by hardware ray tracing and VRAM pressure in Downtown Vice City. Allan v55+ gives you three tailored Bestia profiles:',
    ],
    bullets: [
      'Bestia 2 (Recommended +18–25 Base FPS): Uses Allan Hybrid Zero-RT 2.0 (live time-of-day Radiance Cascades v2 + half-res Glossy SSR + Screen-Space Contact Shadows) and skips heavy BVH rebuilds. Pair with DLSS Preset K (Balanced or Quality) + Allan Clarity.',
      'Bestia 1 (Keep Hardware RT ON): Keeps full hardware RT while activating DLSS Ray Reconstruction + IR Spatial Denoiser Bypass, Edge-Locked VRS, and Far-TLAS skip.',
      'Bestia 3 (Downtown Crusher): Adds 32-bit HDR render targets and Half-Rate Volumetrics on top of Hybrid Zero-RT 2.0 for locked high FPS in dense traffic.',
      'Frame Gen: On RTX 20/30/40, enable Built-in MFG-Unlocker (DLSS FG 2×–4×) with DLSS INT8 OFF, or use FSR/XeSS FG on AMD/Intel.',
    ],
    tip: 'Use Auto-Config → High FPS on Play, or pick Bestia 2 directly for the biggest jump with glossy car and road reflections preserved.',
    cta: { label: 'Go to Play', action: 'faq-open-play' },
  },
  {
    id: 'gpu-highend',
    category: 'gpu',
    badge: 'High-End / 12–32 GB',
    question: 'Best setup for RTX 4070 Ti / 4080 / 4090 / 5080 / 5090 or RX 7900 / 9070?',
    summary: 'Unlock Series X fidelity, Near-Native / Allan Native-FG, DLSS Preset K, and MFG 3×/4×.',
    tags: ['rtx 4070', '4070 ti', '4080', '4090', '5070', '5080', '5090', 'rx 7900', '7900 xtx', '9070', '9070 xt', '12gb', '16gb', '24gb', '32gb', '4k', 'high end', 'ultra'],
    paragraphs: [
      'With 12 GB+ VRAM and fast Ada/Blackwell/RDNA 3–4 RT cores, you can push maximum image clarity without compromise:',
    ],
    bullets: [
      'Profile: Select Series X for maximum internal target fidelity and full hardware RT (or Bestia 1 if you want Ray Reconstruction + Denoiser Bypass).',
      'Image Quality: Try Allan Native-FG (Upscaler = Native) for 1:1 zero-jitter rendering with Frame Generation, or DLSS Preset K at Near-Native (92%) / Quality + Allan Clarity (0.3–0.4).',
      'Multi Frame Generation: RTX 40/50 users can run 2×, 3×, or 4× DLSS Frame Gen (keep DLSS INT8 Off when using MFG-Unlocker).',
      'VRAM Guard: Set to Off or Balanced — you have plenty of VRAM headroom.',
    ],
    tip: 'On NVIDIA, still run PC Setup → Apply NVIDIA Profile (2048 MB shader heap) to prevent driver heap errors.',
    cta: { label: 'Open Graphics', action: 'faq-open-graphics' },
  },
  {
    id: 'gpu-laptop-igpu',
    category: 'gpu',
    badge: 'Laptops & Dual GPU',
    question: 'How should I configure a gaming laptop or a PC with an integrated GPU (iGPU + dGPU)?',
    summary: 'Avoid launching on the iGPU and optionally offload External Frame Generation to it.',
    tags: ['laptop', 'notebook', 'igpu', 'intel', 'uhd', 'iris', 'radeon graphics', 'optimus', 'mux', 'dual gpu', 'lossless scaling', 'external fg', 'overheating'],
    paragraphs: [
      'Laptops frequently default to the integrated GPU, causing instant VRAM crashes ("WaterTarget: no host copy") or 5 FPS slideshows.',
    ],
    bullets: [
      'Force Dedicated GPU: In Windows Settings → System → Display → Graphics, add allan.exe and set it to High Performance (your NVIDIA/AMD GPU).',
      'Thermal Headroom: Use Bestia 2 or Series S + an FPS Cap (e.g. 40 or 60) so the laptop does not thermal-throttle after 10 minutes.',
      'Dual-GPU External FG: If you own Lossless Scaling and have a spare Intel/AMD iGPU, open Graphics → External FG to offload Frame Generation to the iGPU so 100% of your main GPU renders real frames.',
    ],
    tip: 'Plug in your power adapter — Windows silently caps GPU clocks on battery.',
    cta: { label: 'Open External FG', action: 'faq-open-external-fg' },
  },

  // ── Profiles & Bestia ──────────────────────────────────────────────────────
  {
    id: 'profiles-comparison',
    category: 'profiles',
    question: 'What is the difference between Series S, Series X, 1660, Bandaid, and Bestia 1 / 2 / 3?',
    summary: 'Quick cheat-sheet for all 8 hardware profiles.',
    tags: ['profile', 'profiles', 'series s', 'series x', '1660', 'bandaid', 'bestia', 'bestia 1', 'bestia 2', 'bestia 3', 'difference', 'which profile'],
    paragraphs: [
      'Every universal Allan engine and shader-compiler speed boost runs on ALL profiles automatically. The profile chooses the console render budget and RT/lighting strategy:',
    ],
    bullets: [
      'Series S: Lean console targets and lower VRAM use. Great everyday baseline for 8–12 GB GPUs.',
      'Series X: Full console fidelity and higher VRAM budget. Best for 12–24+ GB GPUs.',
      '1660 No-RT / 1660 RT: Ultra-lean Series S budgets tuned for 6–8 GB cards (No-RT turns hardware RT completely off for GTX 10/16 cards).',
      'Bandaid CPU: Optimizes CPU thread topology and SMT core placement for 4–6 core CPUs.',
      'Bestia 1: Full Hardware RT ON + DLSS Ray Reconstruction + Spatial Denoiser Bypass + Edge-Locked VRS + Allan Clarity.',
      'Bestia 2: Allan Hybrid Zero-RT 2.0 (Radiance Cascades v2 + Glossy SSR + Contact Shadows) + Skip RT BVH Build (+18–25 base FPS sweet spot).',
      'Bestia 3: Max FPS Overdrive — Hybrid Zero-RT 2.0 + 32-bit HDR targets + Half-Rate Volumetrics + City Auto-Governor for heavy Downtown traffic.',
    ],
  },
  {
    id: 'profiles-autoconfig',
    category: 'profiles',
    question: 'Should I use Auto-Config (Balanced / High FPS) or pick a Bestia profile manually?',
    summary: 'Auto-Config detects your hardware safely; Bestia profiles let you pick exact RT trade-offs.',
    tags: ['auto config', 'autoconfig', 'balanced', 'high fps', 'recommend', 'beginner', 'first time'],
    paragraphs: [
      'If it is your first launch, click Auto-Config → Balanced or High FPS on the Play page to set safe VRAM budgets, upscaler defaults, and flicker-free settings for your exact GPU and CPU.',
      'Once the game runs cleanly, feel free to test Bestia 1 (full RT), Bestia 2 (+20 FPS Hybrid Zero-RT 2.0), or Bestia 3 (Max FPS) with a single click — your saves are never affected.',
    ],
  },

  // ── Upscaling & Frame Generation ───────────────────────────────────────────
  {
    id: 'upscaling-native-fg',
    category: 'upscaling',
    badge: 'Allan Exclusive',
    question: 'What is Allan Native-FG (Upscaler = Native) and when should I use it?',
    summary: 'Run Frame Generation + Reflex with zero AI upscaler blur, zero jitter, and ~200 MB less VRAM.',
    tags: ['native fg', 'native-fg', 'upscaler native', 'no upscaler', 'blur', 'ghosting', 'dlaa', 'near native', 'ultra+'],
    paragraphs: [
      'Normally, turning off DLSS/FSR/XeSS also disables Frame Generation because Frame Gen needs the game’s depth and motion vectors. Allan Native-FG decouples them completely.',
      'Set Upscaler to Native to keep DLSS-G 2×–4×, FSR-FG, XeSS-FG, and Reflex working while rendering without AI upscaling — zero camera jitter, zero temporal smearing, and a tiny ~0.12 ms anti-aliasing / Catmull-Rom pass.',
    ],
    bullets: [
      'On Series X: Renders at true 100% 1:1 native resolution with FXAA 3.11 edge AA.',
      'On Series S: Unlocks Near-Native (92%) and Ultra+ (85%) scales without triggering the Series S 100% engine assert.',
    ],
    tip: 'Best on RTX 4070+ or when running Bestia 2/3 at 1080p where you have extra GPU headroom and want razor-sharp pixels.',
  },
  {
    id: 'upscaling-dlss-presets',
    category: 'upscaling',
    question: 'DLSS Preset K vs Preset E, and what is Allan Clarity?',
    summary: 'Transformer Preset K gives much cleaner motion and foliage; Allan Clarity sharpens without halos.',
    tags: ['dlss', 'preset k', 'preset e', 'preset m', 'transformer', 'clarity', 'rcas', 'cas', 'sharp', 'blurry', 'pixelated'],
    paragraphs: [
      'DLSS 4.5 Transformer (Preset K) preserves far more road, fence, and foliage detail than the older CNN Preset E, especially on Balanced and Performance modes.',
      'Allan Clarity (Upscaler Sharpener = Allan Clarity, live in F10) applies depth-protected sharpening + local micro-contrast: it lifts detail on characters, cars, and asphalt while keeping 0% noise or edge halos on skies, clouds, and fog.',
    ],
    tip: 'Pair DLSS Preset K (Balanced) + Allan Clarity at 0.45–0.55 for the cleanest 8 GB experience.',
  },
  {
    id: 'upscaling-mfg-int8',
    category: 'upscaling',
    question: 'Why is DLSS Multi Frame Generation (3×/4×) not working or crashing on my RTX 20/30/40?',
    summary: 'Requires Streamline + MFG-Unlocker runtimes AND DLSS INT8 set to Off.',
    tags: ['mfg', '3x', '4x', 'frame gen', 'frame generation', 'dlssg', 'int8', 'streamline', 'rtx 20', 'rtx 30', 'rtx 40', 'not working'],
    paragraphs: [
      'Built-in MFG-Unlocker unlocks native Streamline DLSS Frame Generation (2×, 3×, and 4×) on GeForce RTX 20, 30, and 40 cards.',
    ],
    bullets: [
      'Install both NVIDIA Streamline and MFG-Unlocker in System → Runtimes (SHA-256 verified).',
      'Keep DLSS INT8 (under Advanced) set to Off — custom INT8 frame-gen DLLs conflict with MFG-Unlocker 3×/4×.',
      'Enable Hardware-Accelerated GPU Scheduling (HAGS) in Windows Display Settings (checked automatically in PC Setup).',
      'Remember: Frame Gen works best when your base FPS is at least ~25–30 FPS. Below 20 FPS, use Bestia 2 or Bestia 3 first to raise base FPS.',
    ],
    cta: { label: 'Open Runtimes', action: 'faq-open-runtimes' },
  },
  {
    id: 'upscaling-amd-intel',
    category: 'upscaling',
    question: 'I have an AMD Radeon or Intel Arc GPU — what upscaler and Frame Gen should I use?',
    summary: 'FSR 3.1/4 and Intel XeSS 3.0.2 both work cleanly with 2×–4× Frame Generation.',
    tags: ['amd', 'radeon', 'intel', 'arc', 'fsr', 'fsr 4', 'xess', 'xess fg', 'no nvidia'],
    paragraphs: [
      'Allan supports AMD FidelityFX (FSR 3.1 / FSR 4 on RDNA 4) and Intel XeSS 3.0.2 out of the box:',
    ],
    bullets: [
      'Install FSR and/or XeSS in System → Runtimes.',
      'AMD GPUs: Use FSR Upscaler + FSR Frame Gen (2×) for rock-solid pacing, or try XeSS Upscaler if you prefer its anti-aliasing.',
      'Intel Arc GPUs: Use XeSS Upscaler + XeSS Frame Gen (supports 2×, 3×, and 4× natively on Arc; on NVIDIA/AMD, XeSS FG runs at 2×).',
      'Keep DLSS Ray Reconstruction Off on non-NVIDIA cards (Allan also auto-guards it safely).',
    ],
    cta: { label: 'Open Runtimes', action: 'faq-open-runtimes' },
  },

  // ── Hybrid Zero-RT 2.0 & Ray Tracing ───────────────────────────────────────
  {
    id: 'rt-hybrid-zero-rt',
    category: 'rt',
    badge: '+18–25 Base FPS',
    question: 'What is Allan Hybrid Zero-RT 2.0 and how does it look compared to Hardware RT?',
    summary: 'Replaces heavy Gen-1 hardware RT (~20 ms) with ~1.3 ms native Radiance Cascades v2 + Glossy SSR + Contact Shadows.',
    tags: ['hybrid zero rt', 'zero rt', 'radiance cascades', 'ssr', 'reflections', 'contact shadows', 'bestia 2', 'rt bypass', 'how it looks'],
    paragraphs: [
      'On 8 GB and Gen-1 Turing GPUs (like RTX 2060 Super), hardware ray tracing eats nearly 40% of the entire frame. Simply turning RT off leaves flat lighting and dead reflections.',
      'Allan Hybrid Zero-RT 2.0 replaces those expensive RT passes with a fast native D3D12 compute pipeline (~1.3 ms total):',
    ],
    bullets: [
      'Radiance Cascades 2.5D v2: Live 4-cascade global illumination with automatic sky-band sampling so midday, golden hour, rain, and neon nights match naturally.',
      'Native Half-Res Glossy SSR: Adds real screen-space reflections on car paint, wet asphalt, puddles, and glass while instantly skipping matte walls/grass.',
      'Screen-Space Contact Shadows: Grounds tires, feet, poles, and trees crisply when RT shadows are bypassed.',
      'You can also try Hybrid RT Shadows (in Advanced or F10) if you want real Hardware RT Sun Shadows while still offloading GI & reflections.',
    ],
    tip: 'You can switch RT Bypass modes and adjust GI Intensity / HDR Clamp LIVE in-game by pressing F10!',
  },
  {
    id: 'rt-rr-denoiser-bypass',
    category: 'rt',
    question: 'What does RR Denoiser Bypass do (and why is it enabled in Bestia 1)?',
    summary: 'Eliminates double-denoising when DLSS Ray Reconstruction is ON, saving 3–5 ms and sharpening reflections.',
    tags: ['ray reconstruction', 'rr', 'denoiser', 'rr bypass', 'rrrtblend', 'bestia 1', 'dlssd', 'noisy reflections', 'smear'],
    paragraphs: [
      'By default, the game runs its own heavy spatial + temporal RT reflection denoisers, and then NVIDIA DLSS Ray Reconstruction denoises the image a second time — wasting 3–5 ms and smearing reflections.',
      'RR Denoiser Bypass (Raw Bypass) routes the game’s spatial filter onto its built-in 0-sample fast path while preserving Specular Hit Distance, handing clean 1-frame reflections straight to NVIDIA’s Tensor Cores.',
    ],
    tip: 'Requires NVIDIA RTX + DLSS + Ray Reconstruction ON (nvngx_dlssd.dll). On non-NVIDIA cards or if RR is Off, Allan automatically keeps the standard denoiser active.',
  },

  // ── Stutter & City Performance ─────────────────────────────────────────────
  {
    id: 'stutter-first-launch',
    category: 'stutter',
    question: 'Why does the game stutter during my first 5 minutes or when driving into a new area?',
    summary: 'One-time shader & pipeline compilation — run Prepare Shaders once to eliminate it.',
    tags: ['stutter', 'stuttering', 'hitches', 'freeze', 'lag', 'compiling', 'pipelines', 'prepare shaders', 'first launch'],
    paragraphs: [
      'Every Xbox Series shader must be translated to PC Direct3D 12 DXIL and compiled by your GPU driver once. Doing this during gameplay causes micro-freezes whenever a new material or district loads.',
    ],
    bullets: [
      'Click Prepare Shaders in the top/bottom bar once after installing or updating Allan.',
      'Close heavy background apps (Chrome tabs with hardware acceleration, recorders) on 8 GB GPUs — they compete for VRAM and tank 1% lows.',
      'Ensure your RAM + Windows Page File totals 40 GB or more (check System → PC Setup).',
    ],
    cta: { label: 'Open PC Setup', action: 'faq-open-setup' },
  },
  {
    id: 'stutter-downtown-trees',
    category: 'stutter',
    question: 'FPS drops sharply in Downtown Vice City or when walking/driving near dense trees — how do I fix it?',
    summary: 'Enable Foliage Performance preset, Edge-Locked VRS, City Auto-Governor, or Bestia 2/3.',
    tags: ['downtown', 'city', 'fps drop', 'trees', 'foliage', 'palms', 'vegetation', 'traffic', 'crowd', 'vrs', 'governor'],
    paragraphs: [
      'Dense palm canopies and skyscraper draw calls are the heaviest parts of the map. Allan already applies Close-Range Foliage Adaptive Mip Bias & 7-Tap Cross Voxel Occlusion automatically without blurring roads or buildings.',
    ],
    bullets: [
      'Switch to Bestia 2 or Bestia 3 for the biggest Downtown base-FPS jump (+18 to +35 base FPS on 8 GB cards).',
      'Under Graphics → World & Population, set Trees & Shadows to Performance and lower Crowd / Traffic Density if CPU-limited.',
      'In Advanced mode, keep Variable Rate Shading on Edge-Locked (lossless on sharp edges, roads, and foliage) and Big-City GPU Governor on Auto.',
    ],
  },
  {
    id: 'stutter-cpu-6core',
    category: 'stutter',
    question: 'My CPU is at 90–100% (4-core or 6-core CPU like Ryzen 5 / i5) — what helps?',
    summary: 'Try Bandaid CPU profile or lower Crowd/Traffic density and Subrender Workers.',
    tags: ['cpu', '100%', 'ryzen 5', 'i5', '6 core', '4 core', 'bottleneck', 'bandaid', 'threads', 'workers'],
    paragraphs: [
      'If the Performance Overlay (F9) shows high CPU prep time (>15 ms) while GPU usage sits below 95%, you are CPU-limited:',
    ],
    bullets: [
      'Try the Bandaid CPU profile, which optimizes SMT core placement, thread priorities, and audio buffering.',
      'Lower Crowd Density and Traffic Density under Graphics → World & Population (live in F10).',
      'Keep True D3D12 Async Compute Off unless testing — default Subrender Workers (8) feeds 6C/12T CPUs better.',
    ],
  },

  // ── Crashes & Fixes ────────────────────────────────────────────────────────
  {
    id: 'crash-device-removed',
    category: 'crashes',
    badge: 'Most Common',
    question: 'Game crashes with 0x887A0005 (DXGI_ERROR_DEVICE_REMOVED) or exit -2005270523',
    summary: 'NVIDIA shader heap exhaustion or VRAM overflow — apply NVIDIA Profile and VRAM Guard.',
    tags: ['0x887a0005', '-2005270523', 'device removed', 'device hung', 'tdr', 'crash', 'nvidia', 'nv-profile', 'heap'],
    paragraphs: [
      'On NVIDIA GPUs, the default driver shader heap is too small for large translated shader caches, causing DXGI Device Removed crashes during loading or heavy scenes.',
    ],
    bullets: [
      'Go to System → PC Setup and click Apply NVIDIA Profile (sets a 2048 MB shader heap safely via NVAPI).',
      'On 6–8 GB GPUs, always use a Series S-based profile (Series S, 1660, or Bestia 1/2/3) with VRAM Guard = Aggressive.',
      'Turn True D3D12 Async Compute OFF (under Advanced → Experimental) if you enabled it.',
      'Update to the latest Game Ready / Adrenalin driver and run Prepare Shaders if you just changed GPU drivers.',
    ],
    cta: { label: 'Open PC Setup', action: 'faq-open-setup' },
  },
  {
    id: 'crash-watertarget',
    category: 'crashes',
    question: 'Crash with "WaterTarget: no host copy" or exit -1073740791',
    summary: 'The game launched on an integrated GPU or ran completely out of VRAM.',
    tags: ['watertarget', '-1073740791', 'no host copy', 'vram', 'out of memory', 'igpu', 'crash'],
    paragraphs: [
      'This happens when Windows launches allan.exe on an Intel/AMD integrated GPU instead of your dedicated card, or when VRAM is completely exhausted.',
    ],
    bullets: [
      'Force allan.exe to High Performance in Windows Graphics Settings.',
      'Switch to Series S, 1660 No-RT, or Bestia 2/3 and keep VRAM Guard on Aggressive.',
      'Check System → PC Setup to verify Windows Page File + RAM is at least 40 GB.',
    ],
    cta: { label: 'Open PC Setup', action: 'faq-open-setup' },
  },
  {
    id: 'crash-artifacts-squares',
    category: 'crashes',
    question: 'I see blocky squares on roads/asphalt, pink/purple flickering, or black fog smudges',
    summary: 'Turn off experimental RT throttling, keep GI High with Hardware RT, or switch to Bestia 2.',
    tags: ['squares', 'blocky', 'blocks', 'road', 'asphalt', 'flicker', 'pink', 'purple', 'black fog', 'artifacts', 'glitches', 'rainbow'],
    paragraphs: [
      'Blocky ground squares or flickering almost always come from experimental RT frame-skipping or mixing incompatible settings:',
    ],
    bullets: [
      'Set RT Phase Scheduler (under Advanced) to Off or Balanced — avoid Staggered / Half / Third.',
      'When using Hardware RT, keep Global Illumination Quality on High (Low causes shadow flicker).',
      'If you see rainbow clouds, keep Volumetrics Half-Rate Off (or disable Bestia 3’s half-rate volumetrics in F10).',
      'If artifacts persist after updating Allan, run Prepare Shaders once so fresh shaders replace any older cached blobs.',
    ],
  },
  {
    id: 'crash-export-logs',
    category: 'crashes',
    question: 'How do I report a crash or share my performance stats cleanly?',
    summary: 'Use Export Logs (.zip) — it automatically strips your Windows username and bundles GPU stats.',
    tags: ['logs', 'export', 'bug', 'report', 'zip', 'profiler', 'card times', 'support', 'help'],
    paragraphs: [
      'Allan includes a 1-click sanitized diagnostic bundle generator:',
    ],
    bullets: [
      'After a session or crash, click Export Logs (.zip) on the Play page (Last Session card) or in System → Console & Logs.',
      'Your Windows username and personal folder paths are automatically anonymized before zipping.',
      'For deep GPU bottleneck analysis, turn on Profile GPU Passes (Next Launch Only) in Advanced before playing for 2 minutes, then export logs.',
    ],
  },

  // ── Controls, Saves, Mods & Updates ────────────────────────────────────────
  {
    id: 'extras-controls-prompts',
    category: 'extras',
    question: 'My keyboard prompts look like Xbox buttons, or my DualSense controller is not working properly',
    summary: 'Pick Classic controls in-game for PC prompts; close Steam Input / DS4Windows for native DualSense.',
    tags: ['controls', 'keyboard', 'mouse', 'xbox', 'prompts', 'dualsense', 'ps5', 'controller', 'gamepad', 'triggers', 'rumble', 'steam input'],
    paragraphs: [
      'Allan supports raw 1:1 mouse & keyboard, Xbox controllers, and native PS5 DualSense adaptive triggers/haptics over USB and Bluetooth.',
    ],
    bullets: [
      'For PC key prompts: In-game go to Pause → Settings → Controls → Classic, and set Prompt Style in Controls → Keybinds & DualSense.',
      'For DualSense triggers & lightbar: Close Steam Input and DS4Windows completely so they do not intercept HID access.',
      'Handy hotkeys: F9 cycles the FPS overlay, F10 opens live Allan settings, F11 opens MFG-Unlocker, Alt+Enter toggles borderless fullscreen.',
    ],
  },
  {
    id: 'extras-saves',
    category: 'extras',
    question: 'Are my savegames safe when updating Allan or changing profiles? How does .allansave work?',
    summary: 'Updating never touches saves, and Allan auto-backs up 3 separate save slots with portable export/import.',
    tags: ['save', 'saves', 'savegame', 'backup', 'allansave', 'export', 'import', 'profile 2', 'lost save', 'update'],
    paragraphs: [
      'Your saves live inside data\\<title_id>\\saves and are automatically backed up into save-profiles\\ before every launch and on exit.',
    ],
    bullets: [
      'Switching hardware profiles (Series S, Bestia 1/2/3, Series X) NEVER touches your savegames.',
      'Use Savegame Profile (Default / Profile 2 / Profile 3) on Play to maintain up to three independent story playthroughs.',
      'Click Export to create a SHA-256 verified .allansave file you can back up or transfer to another PC, and Import to restore safely (with an automatic backup of your current save first).',
    ],
  },
  {
    id: 'extras-mods',
    category: 'extras',
    question: 'How do I install .dll or .asi mods safely?',
    summary: 'Drop mods into the mods/ folder or import them directly under Controls → Mods.',
    tags: ['mods', 'mod', 'dll', 'asi', 'plugin', 'script', 'trainer'],
    paragraphs: [
      'Open Controls → Mods in the left rail to enable/disable mod loading with one toggle, add .dll / .asi files directly, or open the mods\\ folder beside allan.exe.',
      'If a game update or mod causes a startup crash, toggle Mods Enabled OFF to instantly isolate whether a mod caused it.',
    ],
    cta: { label: 'Open Mods', action: 'faq-open-mods' },
  },
  {
    id: 'rt-sm610-linalg',
    category: 'rt',
    badge: 'SM 6.10 Tensor Cores',
    question: 'What do I need to run NVIDIA DirectX Linear Algebra (SM 6.10) & Neural Radiance Cache on Tensor Cores?',
    summary: 'Exact GPU, Windows, Agility SDK 1.621, and driver requirements for SM 6.10 dx::linalg.',
    tags: ['sm 6.10', 'sm610', '6.10', 'linalg', 'linear algebra', 'tensor', 'tensor cores', 'cooperative vectors', 'neural radiance cache', 'nrc', 'neural denoiser', 'agility', 'driver', 'nvidia', 'rtx 2060', 'requirements', 'requisitos'],
    paragraphs: [
      'DirectX Linear Algebra (dx::linalg::Matrix) became generally available with DirectX Agility SDK 1.621 + Shader Model 6.10, letting shaders run FP16/INT8 neural networks directly on hardware Tensor / Matrix Cores.',
    ],
    bullets: [
      'Supported GPUs: NVIDIA GeForce RTX 20 / 30 / 40 / 50 series (including RTX 2060 & RTX 2060 SUPER — Turing Tensor Cores are supported!), AMD Radeon RX 9000 series (RDNA 4), and Intel Arc B-Series (XMX). GTX 10/16 cards do not have Tensor Cores.',
      'DirectX Runtime: Microsoft Direct3D 12 Agility SDK 1.621.0 in D3D12\\ — install or update it in one click under System → Runtimes.',
      'GPU Driver: An SM 6.10 + DirectX Linear Algebra capable driver (NVIDIA Game Ready / Studio / Vulkan-DX Developer driver exposing SM 6.10 & Cooperative Vectors; check System → PC Setup → DirectX SM 6.10 & Linear Algebra to confirm live status).',
      'Windows: Windows 11 22H2+ (or updated Windows 10 22H2 x64) with Hardware-Accelerated GPU Scheduling (HAGS) enabled.',
      'Automatic Fallback: If your current driver still reports SM 6.9 or lower, Allan’s Neural Radiance Cache switch STILL works immediately via its built-in compute fallback and upgrades automatically to Tensor Cores the moment you update your driver.',
    ],
    tip: 'Open System → PC Setup after updating your GPU driver and look for green "SM 6.10 + DirectX Linear Algebra Tier 0x10 (FP16 CoopVec)"!',
    cta: { label: 'Check PC Setup', action: 'faq-open-setup' },
  },
  {
    id: 'extras-updating',
    category: 'extras',
    question: 'How do I update Allan without losing my settings, runtimes, or shader cache?',
    summary: 'Click the update button in the bottom-left rail — everything personal is preserved.',
    tags: ['update', 'updater', 'new version', 'v55', 'v56', 'keep settings', 'shader cache', 'vodka'],
    paragraphs: [
      'Allan’s built-in updater verifies SHA-256 checksums and updates only the runtime executable, launcher, and bundled shaders — never touching your saves, launcher-config.json, settings.ini, bindings, runtimes, or caches.',
      'If a new version upgrades the shader compiler, simply click Prepare Shaders once so new shaders compile cleanly ahead of play.',
    ],
  },
]
