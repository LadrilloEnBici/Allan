import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { open, save } from '@tauri-apps/plugin-dialog'
import allanMark from './assets/allan-mark.png'
import {
  advancedEngineFields,
  advancedGroup,
  advancedGroups,
  advancedOverrideFields,
  autoCenterOptions,
  dualsenseFields,
  experimentalSettingKeys,
  friendlyDescriptions,
  gameTabLaunchFields,
  gameTabPathKeys,
  getSettingImpacts,
  graphicsSections,
  graphicsTabFields,
  icons,
  isBinarySwitchDef,
  keybindGroups,
  launchFields,
  pathFields,
  postfxFields,
  worldFields,
  promptStyleOptions,
  runtimeHighlights,
  segmentedTitleControls,
  settingsTabs,
  sprintModeOptions,
  upscalingSections,
  upscalingTabFields,
  type LaunchFieldMeta,
  type SegmentedOption,
  type SettingSectionGroup,
} from './controls'
import { LAUNCHER_LANGUAGES, setLanguage, t } from './i18n'
import { FAQ_CATEGORIES, FAQ_ENTRIES, type FaqCategoryId } from './faq'
import {
  ADVANCED_SECTION_IDS,
  SIMPLE_GRAPHICS_KEYS,
  SIMPLE_UPSCALING_KEYS,
  getSettingHelp,
  isAdvancedOnlyKey,
} from './settingHelp'
import type {
  AutoCenterMode,
  Bindings,
  BindingsPayload,
  Bootstrap,
  CacheResolution,
  Config,
  ControlsTab,
  Definition,
  ExportLogsResult,
  ExportSaveResult,
  Hardware,
  ImportSaveResult,
  Language,
  LastSessionStats,
  LaunchOptions,
  LiveTelemetry,
  LogFilter,
  LogLine,
  ModsInfo,
  Package,
  PathCheckState,
  Paths,
  ProcessKind,
  ProcessStatus,
  PromptStyle,
  RuntimeProgress,
  SaveProfileSummary,
  SaveSource,
  SetupCheck,
  SettingsTab,
  ShaderStats,
  SprintMode,
  StoredLogLine,
  SystemTab,
  Tab,
  UiMode,
  UpdateInfo,
  UpdateProgress,
  Values,
} from './types'
import './theme.css'
import './style.css'
import './shell.css'

const TABS: { id: Tab; label: string; icon: string }[] = [
  { id: 'Play', label: 'Play', icon: icons.play },
  { id: 'Settings', label: 'Graphics', icon: icons.settings },
  { id: 'Controls', label: 'Controls', icon: icons.controls },
  { id: 'System', label: 'System', icon: icons.system },
  { id: 'FAQ', label: 'FAQ', icon: icons.faq },
]

const TITLE_CASE: Values = {
  default: 'Auto',
  borderless: 'Borderless',
  windowed: 'Windowed',
  dlss: 'DLSS',
  fsr: 'FSR',
  xess: 'XeSS',
  rcas: 'RCAS',
  cas: 'CAS',
  clarity: 'Allan Clarity',
  off: 'Off',
  on: 'On',
  boost: 'Boost',
  hardware: 'Hardware',
  native: 'Native / DLAA (100%)',
  'near-native': 'Near-Native (92%)',
  'ultra+': 'Ultra+ (85%)',
  quality: 'Quality',
  balanced: 'Balanced',
  performance: 'Perf',
  'ultra quality': 'Ultra Quality (77%)',
  'ultra performance': 'Ultra Perf',
  '2x': '2×',
  '3x': '3×',
  '4x': '4×',
  low: 'Low',
  medium: 'Medium',
  high: 'High',
  ultra: 'Ultra',
  full: 'Full',
}

const MAX_LOG_LINES = 8000
const app = document.querySelector<HTMLDivElement>('#app')!

/* Application State */
let boot: Bootstrap
let config: Config
let tab: Tab = 'Play'
let hardware: Hardware | undefined
let values: Values = {}
let definitions = new Map<string, Definition>()
let process: ProcessStatus | undefined
let starting = false
let stopping = false
let runtimeBusy = false
let runtimeLoading = false
let runtimeProgress: RuntimeProgress | undefined
let updateInfo: UpdateInfo | undefined
let updateChecking = false
let updateInstalling = false
let updateProgress: UpdateProgress | undefined
let updateDismissed = false
let packages: Package[] = []
let runtimesChecked = false
let runtimeRequest = 0
let settingsRequest = 0
let configQueue: Promise<void> = Promise.resolve()
let settingsQueue: Promise<void> = Promise.resolve()
let pendingSettingWrites: Values = {}
let settingFlushTimer: number | undefined
let savingCount = 0
let saveFlashText = ''
let saveFlashTimer: number | undefined
let ready = false
let pathStates: Record<keyof Paths, PathCheckState> = {
  gameDir: { state: 'missing', detail: 'Checking…' },
  larpExe: { state: 'missing', detail: 'Checking…' },
  dataDir: { state: 'missing', detail: 'Checking…' },
  cacheDir: { state: 'missing', detail: 'Checking…' },
  bindings: { state: 'optional', detail: 'Optional' },
  shaderReplace: { state: 'optional', detail: 'Auto' },
  loadingScreens: { state: 'optional', detail: 'Auto' },
}
type NoticeAction = { label: string; action: string; primary?: boolean }
let notice: { text: string; error: boolean; actions?: NoticeAction[] } | undefined
let logLines: StoredLogLine[] = []
let logFilter: LogFilter = 'all'
let autoScroll = true
let search = ''
let settingsTab: SettingsTab = 'graphics'
let controlsTab: ControlsTab = 'keybinds'
let systemTab: SystemTab = 'setup'
const UI_MODE_KEY = 'allan.uiMode'
let uiMode: UiMode = (() => {
  try {
    return localStorage.getItem(UI_MODE_KEY) === 'advanced' ? 'advanced' : 'simple'
  } catch {
    return 'simple'
  }
})()
let faqCategory: FaqCategoryId = 'all'
let faqSearch = ''
const openFaqIds = new Set<string>(['gpu-8gb-midrange'])
let untestedOpen = false

/* Floating `!` Info Popover State */
let popoverAnchor: HTMLButtonElement | null = null
let popoverPinned = false
let popoverShowTimer: number | undefined
let popoverHideTimer: number | undefined
let bindingsState: Bindings | undefined
let bindingsPath = ''
let bindingsExists = false
let bindingsLoading = false
let bindingsError: string | undefined
let bindingsSaveTimer: number | undefined
let capturingBind: { action: string; index: number | null } | null = null
let lookKeysOpen = false

let telemetry: LiveTelemetry = { startedAt: null, fps: null, frameMs: null, vramUsedMb: null, vramBudgetMb: null, hitches: 0 }
const LAST_SESSION_KEY = 'allan.lastSession.v1'

interface SessionAccumulator {
  startedAt: number
  fpsSum: number
  fpsCount: number
  fpsSamples: number[]
  peakFps: number | null
  frameMsSum: number
  frameMsCount: number
  cpuMsSum: number
  cpuMsCount: number
  p99MsSum: number
  p99MsCount: number
  peakDraws: number | null
  peakVramMb: number | null
  vramBudgetMb: number | null
  hitches: number
  profile: string
}

let activeSession: SessionAccumulator | null = null
let lastSession: LastSessionStats | null = loadLastSession()
let shaderStats: ShaderStats = { translated: null, total: null, cached: null, pipelines: null }
let shaderPipelineSum = 0
let modsInfo: ModsInfo | null = null
let modsLoading = false
let saveProfilesInfo: SaveProfileSummary[] = []

function activeSaveProfileSummary(): SaveProfileSummary | undefined {
  const active = config?.launch?.saveProfile || 'default'
  return saveProfilesInfo.find(p => p.id === active)
}

async function refreshSaveProfiles(): Promise<void> {
  if (!config?.paths?.dataDir) return
  try {
    saveProfilesInfo = await invoke<SaveProfileSummary[]>('save_profiles_info', { config })
    if (tab === 'Play') updateQuickGraphics()
    else if (tab === 'Settings' && settingsTab === 'graphics') drawSettingsTabContent()
  } catch {
    // Ignore when data directory is not configured yet
  }
}

/* ============================================================================
 * Utilities
 * ============================================================================ */

function el<T extends HTMLElement = HTMLElement>(id: string): T | null {
  return document.getElementById(id) as T | null
}

function esc(value: unknown): string {
  return String(value ?? '').replace(/[&<>"']/g, ch => ({
    '&': '&amp;',
    '<': '&lt;',
    '>': '&gt;',
    '"': '&quot;',
    "'": '&#39;',
  })[ch]!)
}

function displayToken(value: string): string {
  return TITLE_CASE[value] ?? value
}

function baseName(path: string): string {
  const clean = path.replace(/[\\/]+$/, '')
  return clean.split(/[\\/]/).pop() || clean
}

function formatBytes(bytes: number): string {
  if (bytes >= 1024 ** 3) return (bytes / 1024 ** 3).toFixed(1).replace(/\.0$/, '') + ' GiB'
  if (bytes >= 1024 ** 2) return (bytes / 1024 ** 2).toFixed(1).replace(/\.0$/, '') + ' MiB'
  if (bytes >= 1024) return Math.round(bytes / 1024) + ' KiB'
  return bytes + ' B'
}

function formatDuration(ms: number): string {
  const totalSec = Math.max(0, Math.floor(ms / 1000))
  const hours = Math.floor(totalSec / 3600)
  const mins = Math.floor((totalSec % 3600) / 60)
  const secs = totalSec % 60
  const pad = (n: number) => String(n).padStart(2, '0')
  return hours > 0 ? `${pad(hours)}:${pad(mins)}:${pad(secs)}` : `${pad(mins)}:${pad(secs)}`
}

function formatTimestamp(): string {
  const d = new Date()
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`
}

function compactGpuName(gpu: string | null | undefined): string {
  if (!gpu) return hardware ? 'No GPU reported' : 'Detecting…'
  return gpu
    .replace(/\bNVIDIA\s+GeForce\s+/i, '')
    .replace(/\bAMD\s+Radeon\s+/i, 'Radeon ')
    .replace(/\bIntel\(R\)\s+/i, 'Intel ')
    .replace(/\(TM\)|\(R\)/g, '')
    .replace(/\s+/g, ' ')
    .trim()
}

function isNvidiaGpu(): boolean {
  return !hardware?.gpu || /nvidia|geforce|rtx|gtx/i.test(hardware.gpu)
}

function isIntelGpu(): boolean {
  return Boolean(hardware?.gpu && /\bintel\b|\barc\b/i.test(hardware.gpu))
}

function frameGenerationOptions(): SegmentedOption[] {
  const gen = settingValue('frame_generator')
  const xessNonIntel = gen === 'xess' && !isIntelGpu()
  const fsrOnly2x = gen === 'fsr'
  if (!xessNonIntel && !fsrOnly2x) return segmentedTitleControls.frame_generation
  const reason = fsrOnly2x
    ? 'FSR Frame Generation supports 2× only.'
    : 'Intel XeSS Frame Generation runs at 2× on NVIDIA/AMD GPUs (3×/4× require Intel Arc).'
  return segmentedTitleControls.frame_generation.map(opt =>
    opt.value === '3x' || opt.value === '4x' ? { ...opt, disabled: true, title: reason } : opt,
  )
}

function larpRootDir(): string {
  return config.paths.larpExe.replace(/[\\/][^\\/]+$/, '')
}

function isBusyProcess(): boolean {
  return starting || !!process?.active
}

function settingValue(key: string): string {
  return pendingSettingWrites[key] ?? values[key] ?? 'default'
}

function isTitleModified(key: string): boolean {
  return settingValue(key) !== 'default'
}

function isLaunchModified(key: keyof LaunchOptions): boolean {
  const cur = config.launch[key]
  const def = boot.defaultLaunch[key]
  if (typeof cur === 'number' && typeof def === 'number') {
    return Math.abs(cur - def) > 1e-5
  }
  return cur !== def
}

function isFieldModified(key: string): boolean {
  if (key === 'resolution') return config.launch.resolution !== boot.defaultLaunch.resolution
  const def = definitions.get(key)
  if (def && !def.launchOnly) return isTitleModified(key)
  return isLaunchModified(key as keyof LaunchOptions)
}

function dlssFgStackState(): {
  checked: boolean
  dlssReady: boolean
  streamlineReady: boolean
  mfgReady: boolean
  missingIds: string[]
} {
  if (!runtimesChecked || packages.length === 0) {
    return { checked: false, dlssReady: false, streamlineReady: false, mfgReady: false, missingIds: [] }
  }
  const ok = (id: string) => {
    const p = packages.find(pkg => pkg.id === id)
    return !!p && p.status !== 'Missing'
  }
  const dlssReady = ok('dlss')
  const streamlineReady = ok('streamline')
  const mfgReady = ok('mfg')
  const missingIds: string[] = []
  if (!dlssReady) missingIds.push('dlss')
  if (!streamlineReady) missingIds.push('streamline')
  if (!mfgReady) missingIds.push('mfg')
  return { checked: true, dlssReady, streamlineReady, mfgReady, missingIds }
}

/** Contextual dimming rules inspired by Downhill Revived (`when` + `offHint`). */
function getFieldDimState(key: string): { disabled: boolean; offHint?: string } {
  if (
    config.launch.anrFrameGeneration !== 'off' &&
    ['frame_generator', 'frame_generation', 'reflex', 'useMfgUnlocker', 'dlssInt8', 'xessFrameGeneration', 'mfgMenuKey'].includes(key)
  ) {
    return {
      disabled: true,
      offHint: 'Controlled by Apex ANR Frame Generation (Beta) at launch. Turn ANR FG off to use this setting.',
    }
  }
  if (config.launch.xessFrameGeneration !== 'off' && ['anrFrameGeneration', 'upscaler', 'frame_generator', 'frame_generation', 'reflex', 'useMfgUnlocker', 'dlssInt8'].includes(key)) {
    return { disabled: true, offHint: 'Controlled by experimental XeSS Frame Generation at launch. Turn XeSS off to use this setting.' }
  }
  const up = settingValue('upscaler')
  const fg = settingValue('frame_generation')
  const fgOff = fg === 'default' || fg === 'off'
  const fgMulti = fg === '3x' || fg === '4x'
  const gen = settingValue('frame_generator')
  const int8SuppressedForMfg = fgMulti && gen !== 'fsr' && config.launch.useMfgUnlocker

  if (key === 'upscaler_mode' || key === 'upscaler_sharpening') {
    if (up === 'off') return { disabled: true, offHint: 'Only when Upscaler is enabled.' }
  }
  if (key === 'dlssPreset' || key === 'ray_reconstruction' || key === 'dlssInt8') {
    if (up === 'off' || up === 'fsr' || up === 'xess') {
      return { disabled: true, offHint: 'Only when Upscaler is set to DLSS or Auto.' }
    }
  }
  if (key === 'dlssInt8' && int8SuppressedForMfg) {
    return {
      disabled: true,
      offHint: 'Automatically suppressed for 3×/4× Frame Generation (DLSS INT8 supports up to 2× on RTX 20/30; Built-in MFG-Unlocker handles 3×/4×).',
    }
  }
  if (key === 'upscaler_sharpener') {
    if (up === 'off' || up === 'fsr' || up === 'xess') {
      return { disabled: true, offHint: 'Only when Upscaler is set to DLSS or Auto (FSR/XeSS handle sharpening).' }
    }
    const sharp = settingValue('upscaler_sharpening')
    if (sharp === 'off') {
      return { disabled: true, offHint: 'Turn on Upscaler Sharpening above to choose RCAS or CAS.' }
    }
  }
  if (key === 'frame_generator') {
    if (fgOff) return { disabled: true, offHint: 'Turn on Frame Generation above to choose DLSS, FSR, or XeSS.' }
  }
  if (key === 'useMfgUnlocker') {
    if (config.launch.dlssInt8 !== 'off' && !fgMulti) {
      return { disabled: true, offHint: 'Disabled while DLSS INT8 is active with 2× FG (DLSS INT8 handles 2× directly; 3×/4× automatically switches to MFG-Unlocker).' }
    }
    if (fgOff) return { disabled: true, offHint: 'Turn on Frame Generation above to use MFG-Unlocker.' }
    if (gen === 'fsr' || gen === 'xess') return { disabled: true, offHint: 'Only used with DLSS Frame Generation.' }
  }
  if (key === 'mfgMenuKey') {
    if (config.launch.xessFrameGeneration === 'off' && (!config.launch.useMfgUnlocker || (config.launch.dlssInt8 !== 'off' && !fgMulti))) {
      return { disabled: true, offHint: 'Only applies when MFG-Unlocker or XeSS Frame Generation is active.' }
    }
  }
  if (key === 'subrenderWorkers' && config.launch.asyncCompute) {
    return {
      disabled: true,
      offHint: 'Locked to 5 (Stock) while True D3D12 Async Compute is active (6–8 workers disable the title\'s async compute queue).',
    }
  }
  if (key === 'rtHalfRate' && config.launch.rtBypass !== 'off') {
    return {
      disabled: true,
      offHint: 'Superseded by RT Bypass (Hemispheric / Radiance Cascades already skips screen-space RTAS ray dispatches). Turn RT Bypass Off to use Half/Third-Rate RT.',
    }
  }
  if ((key === 'rtBypassGiIntensity' || key === 'rtBypassHdrClamp' || key === 'skipRtBuild') && config.launch.rtBypass === 'off') {
    return {
      disabled: true,
      offHint: 'Only applies when RT Bypass (Hemispheric or Radiance Cascades 2.5D) is active.',
    }
  }
  if (key === 'framePacing' || key === 'framePacingOffsetMs') {
    const anyFg =
      config.launch.anrFrameGeneration !== 'off' ||
      config.launch.xessFrameGeneration !== 'off' ||
      !fgOff
    if (anyFg) {
      return {
        disabled: true,
        offHint: 'Automatically disabled while Frame Generation is active (Streamline / XeSS / ANR runs its own frame pacer).',
      }
    }
    if (key === 'framePacingOffsetMs' && config.launch.framePacing === 'off') {
      return { disabled: true, offHint: 'Turn on Step Frame Pacing above to adjust the latency offset.' }
    }
  }
  if (key === 'scaling_mode') {
    if (up !== 'off') return { disabled: true, offHint: 'Only applies when Upscaler is Off (DLSS/FSR override render scale).' }
  }
  if (key === 'motion_blur_limit' || key === 'motion_blur_scale') {
    if (settingValue('motion_blur') === 'off') {
      return { disabled: true, offHint: 'Only applies when Motion Blur is enabled.' }
    }
  }
  return { disabled: false }
}

/* ============================================================================
 * Notices & Instant Auto-Save Persistence
 * ============================================================================ */

function setNotice(text?: unknown, error = false, actions?: NoticeAction[]): void {
  notice = text === undefined || text === '' ? undefined : { text: String(text), error, actions }
  renderNotice()
}

function refineFailureNotice(raw: string): { text: string; actions: NoticeAction[] } {
  const isPagefileOom = /os error 1455|virtual memory \/ pagefile|paging file is too small/i.test(raw)
  const isGpuReset = /0x887a000[567]|gpu driver reset|device removed/i.test(raw)
  const isVramOrOom = !isPagefileOom && /0xc0000409|out of vram/i.test(raw)
  const missingFixes = setupChecks.filter(c => c.fix && c.id !== 'gpu' && c.id !== 'driver')
  const warnings = setupChecks.filter(c => (c.status === 'bad' || c.status === 'warn') && !c.fix)

  const actions: NoticeAction[] = []
  if (missingFixes.length > 0) {
    actions.push({ label: `Apply missing fixes (${missingFixes.length})`, action: 'setup-apply-all', primary: true })
    actions.push({ label: 'Open PC Setup', action: 'notice-open-setup' })
  }

  if (isPagefileOom) {
    const pf = setupChecks.find(c => c.id === 'pagefile')
    if (pf?.fix) {
      return {
        text: `Windows ran out of virtual memory / pagefile (os error 1455): ${pf.detail} Click below to set your pagefile to System Managed, then restart Windows.`,
        actions: [
          { label: 'Set Pagefile to System Managed', action: 'setup-apply-all', primary: true },
          { label: 'Export Logs (.zip)', action: 'export-logs' },
          { label: 'Open PC Setup', action: 'notice-open-setup' },
        ],
      }
    }
    const detail = pf?.status === 'warn' ? ` ${pf.detail}` : ' Free up 20+ GB on your Windows drive (or add a pagefile on another SSD) and close browsers/heavy apps.'
    return {
      text: `Windows ran out of virtual memory / pagefile (os error 1455): Commit limit was exhausted.${detail}`,
      actions: [
        { label: 'Open PC Setup', action: 'notice-open-setup' },
        { label: 'Export Logs (.zip)', action: 'export-logs' },
      ],
    }
  }

  if (isGpuReset || isVramOrOom) {
    const code = /0x887a0006/i.test(raw)
      ? '0x887A0006'
      : /0x887a0007/i.test(raw)
        ? '0x887A0007'
        : isVramOrOom
          ? '0xC0000409'
          : '0x887A0005'
    const prefix = isVramOrOom
      ? `Out of VRAM / memory (${code})`
      : `GPU Driver Reset / Device Removed (${code})`

    if (missingFixes.length > 0) {
      const names = missingFixes.map(c => c.title).join(', ')
      return {
        text: `${prefix}: ${missingFixes.length} PC Setup ${missingFixes.length === 1 ? 'fix is' : 'fixes are'} not applied yet (${names}). Apply them below and try again.`,
        actions: [...actions, { label: 'Export Logs (.zip)', action: 'export-logs' }],
      }
    }

    // All PC Setup fixes are already applied — only suggest settings not yet lowered.
    const tips: string[] = []
    const tex = String(settingValue('texture_detail') ?? 'default').toLowerCase()
    if (tex === 'default' || tex === 'full' || tex === '0') tips.push('lower Texture Detail (-1 or -2)')
    const fg = String(settingValue('frame_generation') ?? 'off').toLowerCase()
    if (fg !== 'off' && fg !== 'default' && fg !== '0') tips.push('try Frame Generation Off')
    const mode = String(settingValue('upscaler_mode') ?? '').toLowerCase()
    if (mode === 'native' || mode === 'ultra quality' || mode === 'quality') {
      tips.push('lower Upscaler Mode to Balanced or Performance')
    }
    if (config.launch.console === 'series-x') {
      tips.push('try Series S profile to cut VRAM usage')
    }
    if (warnings.length > 0) {
      tips.push(`check ${warnings.map(w => w.title).join(', ')} in PC Setup`)
    }
    tips.push('close browsers and overlays (Discord, GeForce Experience, RivaTuner)')

    const nextStep = tips.length > 0 ? `To reduce GPU memory pressure: ${tips.join('; ')}.` : ''
    return {
      text: `${prefix}: your PC Setup checks already pass. ${nextStep} If it keeps happening, use Export Logs (.zip) to share your report.`,
      actions: [
        { label: 'Open Graphics Settings', action: 'notice-open-graphics', primary: true },
        { label: 'Export Logs (.zip)', action: 'export-logs' },
        { label: 'Open Logs Folder', action: 'open-logs' },
      ],
    }
  }

  actions.push({ label: 'Export Logs (.zip)', action: 'export-logs' })
  actions.push({ label: 'Open Logs Folder', action: 'open-logs' })
  return { text: raw, actions }
}

function renderNotice(): void {
  const host = el('notice')
  if (!host) return
  if (!notice) {
    host.hidden = true
    return
  }
  host.hidden = false
  host.classList.toggle('error', notice.error)
  const actionsHtml = notice.actions?.length
    ? `<div class="notice-actions">${notice.actions
        .map(a => `<button type="button" class="btn sm${a.primary ? ' primary' : ''}" data-action="${esc(a.action)}"><span>${esc(a.label)}</span></button>`)
        .join('')}</div>`
    : ''
  host.innerHTML = `<div class="notice-body"><span>${esc(notice.text)}</span>${actionsHtml}</div>
    <button type="button" class="notice-close" data-action="dismiss-notice" aria-label="Dismiss notice">${icons.close}</button>`
}

function flashSaved(label: string): void {
  saveFlashText = label
  window.clearTimeout(saveFlashTimer)
  updateSyncPill()
  saveFlashTimer = window.setTimeout(() => {
    saveFlashText = ''
    updateSyncPill()
  }, 2400)
}

function updateSyncPill(): void {
  const pill = el('settings-sync-pill')
  if (!pill) return
  if (savingCount > 0) {
    pill.classList.add('is-busy')
    pill.innerHTML = `<span class="dot live"></span><span>Saving…</span>`
  } else if (saveFlashText) {
    pill.classList.remove('is-busy')
    pill.innerHTML = `<span class="dot ok"></span><span>${esc(saveFlashText)}</span>`
  } else {
    pill.classList.remove('is-busy')
    pill.innerHTML = `<span class="dot ok"></span><span>Auto-saved</span>`
  }
  pill.classList.toggle('is-flash', savingCount === 0 && !!saveFlashText)
  pill.title = 'Changes save automatically'
}

function saveConfig(flashLabel?: string): Promise<void> {
  const snapshot = structuredClone(config)
  savingCount++
  updateSyncPill()
  const write = configQueue.then(() => invoke<void>('save_config', { config: snapshot }))
  configQueue = write
    .then(() => {
      if (flashLabel) flashSaved(`Saved · ${flashLabel}`)
    })
    .catch(error => setNotice(error, true))
    .finally(() => {
      savingCount = Math.max(0, savingCount - 1)
      updateSyncPill()
    })
  return write
}

function flushSettingWrites(flashLabel?: string): Promise<void> {
  window.clearTimeout(settingFlushTimer)
  settingFlushTimer = undefined
  const batch = { ...pendingSettingWrites }
  const keys = Object.keys(batch)
  if (!keys.length) return settingsQueue
  pendingSettingWrites = {}

  if (!config.paths.dataDir) {
    setNotice('Configure Data Directory in System → Game & Paths to save settings.ini.', true)
    return Promise.resolve()
  }

  savingCount++
  settingsRequest++
  updateSyncPill()
  const dataDir = config.paths.dataDir
  const write = settingsQueue.then(() => invoke<Values>('save_settings', { dataDir, changes: batch }))
  settingsQueue = write
    .then(result => {
      values = result
      if (flashLabel) flashSaved(`Saved · ${flashLabel}`)
    })
    .catch(error => {
      setNotice(error, true)
      void refreshSettings()
    })
    .finally(() => {
      savingCount = Math.max(0, savingCount - 1)
      updateSyncPill()
    })
  return settingsQueue
}

function saveTitleSetting(key: string, nextValue: string, label?: string, debounceMs = 0): void {
  if (nextValue === 'default') delete values[key]
  else values[key] = nextValue
  pendingSettingWrites[key] = nextValue

  // Clamp 3x/4x down to 2x when switching to a generator that caps this GPU at 2x.
  if (key === 'frame_generator' && (nextValue === 'fsr' || (nextValue === 'xess' && !isIntelGpu()))) {
    const fg = settingValue('frame_generation')
    if (fg === '3x' || fg === '4x') {
      values.frame_generation = '2x'
      pendingSettingWrites.frame_generation = '2x'
    }
  }

  const readable = label ?? definitions.get(key)?.label ?? key
  const valLabel = nextValue === 'default' ? 'Auto' : formatChoiceLabel(nextValue)
  const flashMsg = `${readable}: ${valLabel}`

  if (debounceMs > 0) {
    window.clearTimeout(settingFlushTimer)
    settingFlushTimer = window.setTimeout(() => {
      void flushSettingWrites(flashMsg)
    }, debounceMs)
  } else {
    void flushSettingWrites(flashMsg)
  }
}

/* ============================================================================
 * Live Process Log Parsing (FPS, Session Telemetry & Shader Prep Counters)
 * ============================================================================ */

function loadLastSession(): LastSessionStats | null {
  try {
    const raw = localStorage.getItem(LAST_SESSION_KEY)
    if (!raw) return null
    const parsed = JSON.parse(raw) as LastSessionStats
    if (typeof parsed?.endedAt !== 'number' || typeof parsed?.durationMs !== 'number') return null
    return parsed
  } catch {
    return null
  }
}

function saveLastSession(stats: LastSessionStats | null): void {
  lastSession = stats
  try {
    if (stats) localStorage.setItem(LAST_SESSION_KEY, JSON.stringify(stats))
    else localStorage.removeItem(LAST_SESSION_KEY)
  } catch {
    // Ignore storage quota / privacy mode errors
  }
}

function formatProfileSnapshot(): string {
  const parts: string[] = []
  const consoleMap: Record<string, string> = {
    'series-s': 'Series S',
    'series-s-1660': '1660 No-RT',
    'series-s-1660-rt': '1660 RT',
    'series-s-bandaid': 'Bandaid CPU',
    'series-x': 'Series X',
    'bestia-1': 'Bestia 1',
    'bestia-2': 'Bestia 2',
    'bestia-3': 'Bestia 3',
  }
  parts.push(consoleMap[config.launch.console] ?? config.launch.console)
  parts.push(config.launch.resolution === 'default' ? 'Auto Res' : config.launch.resolution.replace('x', '×'))

  const up = settingValue('upscaler')
  const mode = settingValue('upscaler_mode')
  const fg = settingValue('frame_generation')
  if (config.launch.anrFrameGeneration !== 'off') {
    parts.push(`ANR ${config.launch.anrFrameGeneration.toUpperCase()}`)
  } else if (config.launch.xessFrameGeneration !== 'off') {
    parts.push(`XeSS ${config.launch.xessFrameGeneration.toUpperCase()}`)
  } else {
    if (up === 'off') parts.push('Native')
    else parts.push(`${up === 'fsr' ? 'FSR' : up === 'xess' ? 'XeSS' : 'DLSS'} ${formatChoiceLabel(mode === 'default' ? 'quality' : mode)}`)
    if (fg !== 'default' && fg !== 'off') parts.push(`${fg.toUpperCase()} FG`)
  }
  if (config.launch.cityGovernor !== 'off') parts.push(`Gov ${formatChoiceLabel(config.launch.cityGovernor)}`)
  if (config.launch.vrsMode !== 'off') parts.push(`VRS ${formatChoiceLabel(config.launch.vrsMode)}`)
  return parts.join(' · ')
}

function formatSessionSummaryText(stats: LastSessionStats): string {
  const lines = [
    `Ended At      : ${new Date(stats.endedAt).toISOString()}`,
    `Allan Version : v${stats.allanVersion}`,
    `Outcome       : ${stats.outcome}${stats.exitMessage ? ` (${stats.exitMessage})` : ''}`,
    `Duration      : ${formatDuration(stats.durationMs)} (${Math.round(stats.durationMs / 1000)}s)`,
    `Profile       : ${stats.profile}`,
    `Avg FPS       : ${stats.avgFps != null ? stats.avgFps.toFixed(1) : 'n/a'} (Peak: ${stats.peakFps != null ? stats.peakFps.toFixed(1) : 'n/a'}, Samples: ${stats.samples})`,
    `1% Low FPS    : ${stats.low1Fps != null ? stats.low1Fps.toFixed(1) : 'n/a'}`,
    `Avg FrameTime : ${stats.avgFrameMs != null ? `${stats.avgFrameMs.toFixed(1)} ms` : 'n/a'}${stats.avgCpuMs != null ? ` (CPU prep: ${stats.avgCpuMs.toFixed(1)} ms)` : ''}`,
    `Peak Draws    : ${stats.peakDraws != null ? `${Math.round(stats.peakDraws)} draws/frame` : 'n/a'}`,
    `Peak VRAM     : ${stats.peakVramMb != null ? `${stats.peakVramMb} MiB${stats.vramBudgetMb ? ` / ${stats.vramBudgetMb} MiB budget` : ''}` : 'n/a'}`,
    `Hitches       : ${stats.hitches}`,
  ]
  return lines.join('\n')
}

function resetLiveMetrics(kind: ProcessKind): void {
  const now = Date.now()
  telemetry = { startedAt: now, fps: null, frameMs: null, vramUsedMb: null, vramBudgetMb: null, hitches: 0 }
  if (kind === 'play') {
    activeSession = {
      startedAt: now,
      fpsSum: 0,
      fpsCount: 0,
      fpsSamples: [],
      peakFps: null,
      frameMsSum: 0,
      frameMsCount: 0,
      cpuMsSum: 0,
      cpuMsCount: 0,
      p99MsSum: 0,
      p99MsCount: 0,
      peakDraws: null,
      peakVramMb: null,
      vramBudgetMb: null,
      hitches: 0,
      profile: formatProfileSnapshot(),
    }
  } else if (kind === 'shaders') {
    shaderStats = { translated: null, total: null, cached: null, pipelines: null }
    shaderPipelineSum = 0
  }
}

function finalizePlaySession(failed: boolean, wasStopped: boolean, exitMessage?: string): void {
  const acc = activeSession
  activeSession = null
  if (!acc) return
  const endedAt = Date.now()
  const durationMs = Math.max(0, endedAt - acc.startedAt)
  if (!failed && durationMs < 2000 && acc.fpsCount === 0) return

  const avgFps = acc.fpsCount > 0 ? acc.fpsSum / acc.fpsCount : null
  const avgFrameMs = acc.frameMsCount > 0 ? acc.frameMsSum / acc.frameMsCount : null
  const avgCpuMs = acc.cpuMsCount > 0 ? acc.cpuMsSum / acc.cpuMsCount : null

  let low1Fps: number | null = null
  if (acc.p99MsCount > 0) {
    const avgP99 = acc.p99MsSum / acc.p99MsCount
    if (avgP99 > 0.5) low1Fps = 1000 / avgP99
  } else if (acc.fpsSamples.length >= 3) {
    const sorted = [...acc.fpsSamples].sort((a, b) => a - b)
    const idx = Math.max(0, Math.floor(sorted.length * 0.05))
    low1Fps = sorted[idx]
  }

  const outcome: LastSessionStats['outcome'] = failed ? 'crash' : wasStopped ? 'stopped' : 'completed'
  const summary: LastSessionStats = {
    endedAt,
    durationMs,
    outcome,
    exitMessage: exitMessage?.trim() ? exitMessage.trim() : null,
    avgFps,
    low1Fps,
    peakFps: acc.peakFps,
    avgFrameMs,
    avgCpuMs,
    peakDraws: acc.peakDraws,
    peakVramMb: acc.peakVramMb,
    vramBudgetMb: acc.vramBudgetMb,
    hitches: acc.hitches,
    samples: acc.fpsCount,
    profile: acc.profile,
    allanVersion: formatAllanVersion(boot?.appVersion),
  }
  saveLastSession(summary)
  updateLastSessionCard()
}

function ingestLogMetrics(line: LogLine): void {
  const text = line.text
  if (process?.active && process.kind === 'play') {
    let uiDirty = false
    const fpsMatch = text.match(/\b(\d+(?:\.\d+)?)\s*fps(?:,\s*(\d+(?:\.\d+)?)\s*ms\/frame)?/i)
    if (fpsMatch) {
      const fps = Number.parseFloat(fpsMatch[1])
      if (Number.isFinite(fps) && fps > 0.5 && fps < 1000) {
        telemetry.fps = fps
        if (activeSession) {
          activeSession.fpsSum += fps
          activeSession.fpsCount += 1
          if (activeSession.fpsSamples.length < 4000) activeSession.fpsSamples.push(fps)
          if (activeSession.peakFps == null || fps > activeSession.peakFps) activeSession.peakFps = fps
        }
        uiDirty = true
      }
      if (fpsMatch[2]) {
        const ms = Number.parseFloat(fpsMatch[2])
        if (Number.isFinite(ms) && ms > 0 && ms < 10000) {
          telemetry.frameMs = ms
          if (activeSession) {
            activeSession.frameMsSum += ms
            activeSession.frameMsCount += 1
          }
          uiDirty = true
        }
      }
      const cpuMatch = text.match(/\((\d+(?:\.\d+)?)\s*ms\s+preparing:/i)
      if (cpuMatch && activeSession) {
        const cpuMs = Number.parseFloat(cpuMatch[1])
        if (Number.isFinite(cpuMs)) {
          activeSession.cpuMsSum += cpuMs
          activeSession.cpuMsCount += 1
        }
      }
      const drawsMatch = text.match(/\b(\d+)\s+draws\/frame/i)
      if (drawsMatch && activeSession) {
        const draws = Number.parseInt(drawsMatch[1], 10)
        if (Number.isFinite(draws) && (activeSession.peakDraws == null || draws > activeSession.peakDraws)) {
          activeSession.peakDraws = draws
        }
      }
    }

    const p99Match = text.match(/99th\s+percentile\s+(\d+(?:\.\d+)?)/i)
    if (p99Match && activeSession) {
      const p99Ms = Number.parseFloat(p99Match[1])
      if (Number.isFinite(p99Ms) && p99Ms > 0.5 && p99Ms < 10000) {
        activeSession.p99MsSum += p99Ms
        activeSession.p99MsCount += 1
      }
    }

    const vramMatch = text.match(/\b(?:vram_)?used_mb[=:]\s*(\d+)(?:[^\n]*?\b(?:vram_)?budget_mb[=:]\s*(\d+))?/i)
    if (vramMatch) {
      const used = Number.parseInt(vramMatch[1], 10)
      const budget = vramMatch[2] ? Number.parseInt(vramMatch[2], 10) : null
      if (Number.isFinite(used) && used > 0) {
        telemetry.vramUsedMb = used
        if (budget && Number.isFinite(budget) && budget > 0) telemetry.vramBudgetMb = budget
        if (activeSession) {
          if (activeSession.peakVramMb == null || used > activeSession.peakVramMb) activeSession.peakVramMb = used
          if (budget && Number.isFinite(budget) && budget > 0) activeSession.vramBudgetMb = budget
        }
        uiDirty = true
      }
    }

    if (/\bhitch:\s*slow frame/i.test(text)) {
      telemetry.hitches += 1
      if (activeSession) activeSession.hitches += 1
      uiDirty = true
    }

    if (uiDirty) {
      updateHeroLiveReadout()
      updateTopbarLiveChip()
    }
  }

  if (process?.active && process.kind === 'shaders') {
    let changed = false
    const prog = text.match(/PROGRESS\s+(\d+)\/(\d+)/i)
    if (prog) {
      shaderStats.translated = Number.parseInt(prog[1], 10)
      shaderStats.total = Number.parseInt(prog[2], 10)
      changed = true
    }
    const progs = text.match(/programs\s+(\d+)\s+translated\s+of\s+(\d+)/i)
    if (progs) {
      shaderStats.translated = Number.parseInt(progs[1], 10)
      shaderStats.total = Number.parseInt(progs[2], 10)
      changed = true
    }
    const cachedKv = text.match(/(?:cached|cache\s*hits?)[=:\s]+(\d+)/i)
    if (cachedKv) {
      shaderStats.cached = Number.parseInt(cachedKv[1], 10)
      changed = true
    } else {
      const dups = text.match(/containers\s+\d+\s+\((\d+)\s+duplicates?\s+skipped\)/i)
      if (dups) {
        shaderStats.cached = Number.parseInt(dups[1], 10)
        changed = true
      }
    }
    const pipeKv = text.match(/pipelines[=:\s]+(\d+)/i)
    if (pipeKv) {
      shaderStats.pipelines = Number.parseInt(pipeKv[1], 10)
      changed = true
    } else {
      const dxilPipe = text.match(/(\d+)\s+pipelines\b/i)
      if (dxilPipe) {
        shaderPipelineSum += Number.parseInt(dxilPipe[1], 10)
        shaderStats.pipelines = shaderPipelineSum
        changed = true
      }
    }
    if (changed) updateShaderDrawer()
  }
}

/* ============================================================================
 * Chrome, Navigation & Live Indicator Updates
 * ============================================================================ */

function getPageTitleHtml(): string {
  if (tab === 'Settings') return '<b>Graphics</b> &amp; Tuning'
  if (tab === 'Controls') return '<b>Controls</b> &amp; Mods'
  if (tab === 'System') return '<b>System</b> &amp; Diagnostics'
  if (tab === 'FAQ') return '<b>FAQ</b> &amp; GPU Guide'
  if (process?.active && process.kind === 'play') return 'Playing <b>GTA VI</b>'
  if (process?.active && process.kind === 'shaders') return 'Preparing <b>shaders</b>'
  if (!ready) return 'Set up <b>Allan</b>'
  return 'Ready to <b>play</b>'
}

function formatAllanVersion(raw?: string): string {
  const s = (raw || '21').replace(/^v/i, '').trim()
  const m = s.match(/^(\d+)\.0\.0$/)
  return m ? m[1] : s
}

function getTopbarSubtitle(): string {
  switch (tab) {
    case 'Play':
      return ready
        ? `Allan v${formatAllanVersion(boot?.appVersion)} · Quick settings auto-save. Hover or click ! beside any setting for tips.`
        : 'Two steps: point Allan at the game and at allan.exe. Everything else is set up for you.'
    case 'Settings':
      if (settingsTab === 'external_fg') {
        return 'Lossless Scaling guide & Dual-GPU / iGPU frame generation offload for laptops and multi-GPU PCs.'
      }
      return uiMode === 'simple'
        ? 'Simple mode: showing essential everyday controls. Switch to Advanced in the top bar for GPU Lab & engine overrides.'
        : 'Advanced mode: all graphics, GPU Lab, RT Boosters, and engine overrides unlocked. Auto-saved to settings.ini.'
    case 'Controls':
      if (controlsTab === 'mods') {
        const total = modsInfo?.mods.length ?? 0
        const active = modsInfo?.mods.filter(m => m.enabled).length ?? 0
        return modsInfo
          ? `${active} / ${total} mods active · ${modsInfo.dir}`
          : 'Manage .dll and .asi plugins loaded beside allan.exe.'
      }
      return 'Keyboard, mouse, DualSense adaptive triggers, and button prompts synced to bindings.ini.'
    case 'System':
      if (systemTab === 'runtimes') {
        const verified = packages.filter(p => p.status === 'Verified').length
        return runtimesChecked
          ? `${verified} / ${packages.length} runtimes verified · SHA-256`
          : 'Signed DLSS, FSR, XeSS, Agility SDK & MFG-Unlocker runtimes.'
      }
      if (systemTab === 'game') {
        return 'Startup options, launcher language & scale, game folders, and NVIDIA driver profile.'
      }
      if (systemTab === 'console') {
        return `${logLines.length.toLocaleString()} log lines captured · Export sanitized diagnostic .zip anytime.`
      }
      return 'Hardware inspection, Windows crash/FPS checks, save imports, and shareable JSON profiles.'
    case 'FAQ':
      return 'Hardware tuning guides from GTX 1060 6 GB to RTX 5090, Bestia profiles, crash fixes, and tips.'
  }
}

function updateTopbarLiveChip(): void {
  const chip = el('topbar-live-chip')
  if (!chip) return
  if (process?.active) {
    chip.hidden = false
    const label = el('topbar-live-label')
    if (label) {
      if (process.kind === 'play') {
        const elapsed = telemetry.startedAt ? formatDuration(Date.now() - telemetry.startedAt) : '00:00'
        const fpsPart = telemetry.fps != null ? ` · ${telemetry.fps.toFixed(0)} FPS` : ''
        label.textContent = `Running ${elapsed}${fpsPart}`
      } else if (process.kind === 'shaders') {
        const pct =
          process.done != null && process.total != null && process.total > 0
            ? ` ${Math.round((Math.min(process.done, process.total) / process.total) * 100)}%`
            : ''
        label.textContent = `Shaders${pct}`
      } else {
        label.textContent = 'NV Profile…'
      }
    }
  } else if (runtimeBusy) {
    chip.hidden = false
    const label = el('topbar-live-label')
    if (label) label.textContent = runtimeProgress?.message ? `Installing · ${runtimeProgress.message}` : 'Installing runtimes…'
  } else {
    chip.hidden = true
  }
}

function updateSystemBadges(): void {
  const missingRuntimes =
    runtimesChecked && packages.length > 0 ? packages.filter(p => p.status !== 'Verified').length : 0
  const setupProblems = setupChecks.filter(c => c.status === 'bad' || c.status === 'warn').length
  const totalAlerts = missingRuntimes + setupProblems

  const systemBadge = el('nav-badge-system')
  if (systemBadge) {
    systemBadge.hidden = totalAlerts === 0
    systemBadge.textContent = String(totalAlerts)
  }

  const systemDot = el('nav-dot-system')
  if (systemDot) systemDot.hidden = !process?.active

  const subSetup = el('sys-badge-setup')
  if (subSetup) {
    subSetup.hidden = setupProblems === 0
    subSetup.textContent = String(setupProblems)
  }
  const subRuntimes = el('sys-badge-runtimes')
  if (subRuntimes) {
    subRuntimes.hidden = missingRuntimes === 0
    subRuntimes.textContent = String(missingRuntimes)
  }
  const subConsoleDot = el('sys-dot-console')
  if (subConsoleDot) subConsoleDot.hidden = !process?.active
}

function updateChrome(): void {
  for (const btn of document.querySelectorAll<HTMLButtonElement>('[data-tab]')) {
    const selected = btn.dataset.tab === tab
    btn.setAttribute('aria-selected', String(selected))
    btn.tabIndex = selected ? 0 : -1
  }

  for (const btn of document.querySelectorAll<HTMLButtonElement>('#ui-mode-toggle [data-ui-mode]')) {
    btn.setAttribute('aria-pressed', String(btn.dataset.uiMode === uiMode))
  }

  updateSystemBadges()

  const statusDot = el('rail-status-dot')
  const statusText = el('rail-status-text')
  if (statusDot && statusText) {
    statusDot.className = 'dot'
    if (stopping) {
      statusDot.classList.add('warn')
      statusText.textContent = 'Stopping…'
    } else if (process?.active) {
      statusDot.classList.add('live')
      if (process.kind === 'play') {
        const elapsed = telemetry.startedAt ? formatDuration(Date.now() - telemetry.startedAt) : '00:00'
        statusText.textContent = `Running · ${elapsed}`
      } else if (process.kind === 'shaders') {
        const pct =
          process.done != null && process.total != null && process.total > 0
            ? ` · ${Math.round((Math.min(process.done, process.total) / process.total) * 100)}%`
            : ''
        statusText.textContent = `Shaders${pct}`
      } else {
        statusText.textContent = 'NV Profile…'
      }
    } else if (starting) {
      statusDot.classList.add('live')
      statusText.textContent = 'Starting…'
    } else if (updateInstalling) {
      statusDot.classList.add('live')
      statusText.textContent = 'Updating…'
    } else if (runtimeBusy) {
      statusDot.classList.add('live')
      statusText.textContent = 'Installing…'
    } else if (process?.failed) {
      statusDot.classList.add('danger')
      statusText.textContent = 'Last run failed'
    } else if (ready) {
      statusDot.classList.add('ok')
      statusText.textContent = 'Ready to play'
    } else {
      statusDot.classList.add('warn')
      statusText.textContent = 'Setup required'
    }
  }

  const engineDot = el('rail-engine-dot')
  const engineLabel = el('rail-engine-label')
  if (engineDot && engineLabel) {
    const ok = pathStates.larpExe.state === 'ok'
    engineDot.className = `status-dot ${ok ? 'is-ok' : 'is-warn'}`
    engineLabel.textContent = ok ? 'Engine allan.exe' : 'Engine missing'
  }
  const launcherVer = el('rail-launcher-ver')
  if (launcherVer && boot?.appVersion) {
    launcherVer.textContent = `Launcher v${formatAllanVersion(boot.appVersion)}`
  }
  const railProg = el('rail-progress-card')
  if (railProg) {
    const showProg = Boolean(process?.active)
    railProg.hidden = !showProg
    if (showProg && process) {
      const pct =
        process.done != null && process.total != null && process.total > 0
          ? Math.round((Math.min(process.done, process.total) / process.total) * 100)
          : null
      const progLabel = el('rail-progress-label')
      const progPct = el('rail-progress-pct')
      const progFill = el('rail-progress-fill')
      if (progLabel) {
        progLabel.textContent =
          process.kind === 'shaders'
            ? 'Preparing shaders…'
            : process.kind === 'play'
              ? 'Game running'
              : 'NVIDIA profile…'
      }
      if (progPct) {
        progPct.textContent = pct !== null ? `${pct}%` : 'LIVE'
      }
      if (progFill) {
        progFill.style.width = pct !== null ? `${pct}%` : '100%'
        progFill.classList.toggle('indeterminate', pct === null)
      }
    }
  }

  const titleEl = el('topbar-title')
  const metaEl = el('topbar-meta')
  if (titleEl) titleEl.innerHTML = getPageTitleHtml()
  if (metaEl) metaEl.textContent = getTopbarSubtitle()
  updateTopbarLiveChip()

  const quickLaunch = el<HTMLButtonElement>('topbar-launch')
  if (quickLaunch) {
    const isRunning = !!process?.active
    const label = isRunning
      ? stopping
        ? process?.kind === 'play' ? t('Stopping…') : t('Canceling…')
        : process?.kind === 'play' ? t('Stop') : t('Cancel')
      : starting
        ? t('Starting…')
        : t('Play')
    quickLaunch.innerHTML = `${isRunning ? icons.stop : icons.play}<span>${esc(label)}</span>`
    quickLaunch.classList.toggle('is-running', isRunning)
    quickLaunch.disabled = stopping || starting || runtimeBusy || updateInstalling || (!isRunning && !ready)
    quickLaunch.title = !isRunning && !ready ? 'Finish setup on the Play page first' : ''
  }

  updateHeroButtons()
  updateShaderDrawer()
  updateSyncPill()
  drawUpdateUi()

  for (const btn of document.querySelectorAll<HTMLButtonElement>('[data-process]')) {
    btn.disabled = isBusyProcess() || runtimeBusy || updateInstalling || !config.paths.larpExe
  }
  for (const btn of document.querySelectorAll<HTMLButtonElement>('[data-runtime]')) {
    btn.disabled = isBusyProcess() || runtimeBusy || updateInstalling || btn.dataset.unavailable === 'true'
  }
  for (const btn of document.querySelectorAll<HTMLButtonElement>('[data-action="install-dlss-fg"]')) {
    btn.disabled = isBusyProcess() || runtimeBusy || updateInstalling || !config.paths.larpExe
  }
}

/* ============================================================================
 * Shared Control Renderers (Clean Flat Hairline Rows)
 * ============================================================================ */

function formatChoiceLabel(value: string): string {
  if (TITLE_CASE[value]) return TITLE_CASE[value]
  if (/^\d+x\d+$/.test(value)) return value.replace('x', '×')
  return value.charAt(0).toUpperCase() + value.slice(1)
}

function renderSegmentedHtml(
  kind: 'setting' | 'option',
  key: string,
  current: string,
  options: SegmentedOption[],
  disabled = false,
): string {
  return `<div class="segmented" role="radiogroup" aria-label="${esc(key)}">${options
    .map(opt => {
      const pressed = opt.matches ? opt.matches.includes(current) : current === opt.value
      const isDisabled = disabled || Boolean(opt.disabled)
      const titleAttr = opt.title ? ` title="${esc(opt.title)}"` : ''
      return `<button type="button" class="seg-btn" data-seg-kind="${kind}" data-seg-key="${esc(key)}" data-seg-value="${esc(opt.value)}" aria-pressed="${pressed}"${titleAttr}${isDisabled ? ' disabled' : ''}>${esc(t(opt.label))}</button>`
    })
    .join('')}</div>`
}

function formatSliderReadout(
  key: string,
  val: string,
): { text: string; isDefault: boolean; index: number; min: number; max: number; pct: number } {
  if (key === 'upscaler_sharpening') {
    const steps = ['off', '0.1', '0.2', '0.3', '0.4', '0.5', '0.6', '0.7', '0.8', '0.9', '1']
    if (val === 'default') return { text: 'Auto (0.2)', isDefault: true, index: 2, min: 0, max: 10, pct: 20 }
    if (val === 'off') return { text: 'Off', isDefault: false, index: 0, min: 0, max: 10, pct: 0 }
    const idx = Math.max(0, steps.indexOf(val))
    const numeric = Number.parseFloat(val)
    return {
      text: Number.isFinite(numeric) ? numeric.toFixed(1) : val,
      isDefault: false,
      index: idx,
      min: 0,
      max: 10,
      pct: (idx / 10) * 100,
    }
  }
  if (val === 'default') {
    return { text: 'Auto (2.40)', isDefault: true, index: 15, min: 0, max: 30, pct: 50 }
  }
  const num = Number.parseInt(val, 10)
  const clamped = Number.isFinite(num) ? Math.min(30, Math.max(0, num)) : 15
  const gammaVal = (clamped * 0.0533 + 1.6).toFixed(2)
  return {
    text: `${clamped} · ${gammaVal}γ`,
    isDefault: false,
    index: clamped,
    min: 0,
    max: 30,
    pct: (clamped / 30) * 100,
  }
}

function isUltrawideResolution(res: string): boolean {
  const m = /^(\d+)[xX](\d+)$/.exec(res.trim())
  if (!m) return false
  const w = Number(m[1])
  const h = Number(m[2])
  return h > 0 && w / h > 1.85
}

const resolutionLabels: Record<string, string> = {
  '3440x1440': '3440×1440 (21:9 UWQHD)',
  '2560x1080': '2560×1080 (21:9 UWFHD)',
  '2224x936': '2224×936 (21:9 936p — High FPS)',
  '1920x816': '1920×816 (21:9 816p — Max FPS)',
  '1712x720': '1712×720 (21:9 720p — Ultra FPS)',
  '5120x1440': '5120×1440 (32:9 DQHD)',
  '3840x1080': '3840×1080 (32:9 DFHD)',
  '2560x720': '2560×720 (32:9 720p)',
  '3840x2160': '3840×2160 (4K 16:9)',
  '2560x1440': '2560×1440 (1440p 16:9)',
  '1920x1080': '1920×1080 (1080p 16:9)',
  '1664x936': '1664×936 (936p 16:9)',
  '1280x720': '1280×720 (720p 16:9)',
}

function dlssRenderScaleSummary(res: string): string {
  const m = /^(\d+)[xX](\d+)$/.exec(res.trim())
  if (!m) {
    return config.launch.ultrawide
      ? 'Uses monitor native resolution via VI-Ultrawide, scaled internally by DLSS/FSR.'
      : 'Output display resolution (16:9, 21:9, or 32:9).'
  }
  const ow = Number(m[1])
  const oh = Number(m[2])
  const up = settingValue('upscaler')
  if (up === 'off') {
    return `${ow}×${oh} native output (upscaler Off).`
  }
  const mode = settingValue('upscaler_mode')
  const scaleMap: Record<string, [number, string]> = {
    native: [1.0, 'Native / DLAA'],
    'near-native': [0.92, 'Near-Native'],
    'ultra+': [0.85, 'Ultra+'],
    'ultra quality': [0.77, 'Ultra Quality'],
    quality: [0.6667, 'Quality'],
    balanced: [0.58, 'Balanced'],
    performance: [0.5, 'Performance'],
    'ultra performance': [0.3333, 'Ultra Performance'],
  }
  const [scale, modeLabel] = scaleMap[mode] ?? [0.6667, 'Quality']
  const grid = 16
  const snap = (out: number) => Math.max(1, Math.min(Math.floor(out / grid), Math.floor((out * scale) / grid + 0.5))) * grid
  const rw = snap(ow)
  const rh = snap(oh)
  const upLabel = up === 'fsr' ? 'FSR' : up === 'xess' ? 'XeSS' : up === 'native' ? 'Native-FG' : 'DLSS'
  const uwNote = isUltrawideResolution(res) ? ' (Ultrawide auto-enabled)' : ''
  return `${ow}×${oh} → ${upLabel} ${modeLabel} renders at ${rw}×${rh}${uwNote}.`
}

function renderResolutionSelectHtml(id: string, disabled = false): string {
  const resDef = definitions.get('resolution')
  const choices = resDef?.choices ?? [
    '3840x2160', '2560x1440', '1920x1080', '1664x936', '1280x720',
    '3440x1440', '2560x1080', '2224x936', '1920x816', '1712x720',
    '5120x1440', '3840x1080', '2560x720',
  ]
  const current = config.launch.resolution
  const std169: string[] = []
  const uw219: string[] = []
  const uw329: string[] = []
  for (const c of choices) {
    const m = /^(\d+)[xX](\d+)$/.exec(c)
    if (!m) {
      std169.push(c)
      continue
    }
    const aspect = Number(m[1]) / Math.max(1, Number(m[2]))
    if (aspect >= 3.0) uw329.push(c)
    else if (aspect > 1.85) uw219.push(c)
    else std169.push(c)
  }
  const optHtml = (c: string) =>
    `<option value="${esc(c)}"${current === c ? ' selected' : ''}>${esc(resolutionLabels[c] ?? formatChoiceLabel(c))}</option>`
  const autoLabel = config.launch.ultrawide ? 'Auto (Monitor Native Ultrawide)' : 'Auto (Desktop)'
  const groups = [
    `<option value="default"${current === 'default' ? ' selected' : ''}>${esc(autoLabel)}</option>`,
    uw219.length ? `<optgroup label="21:9 Ultrawide (DLSS-scaled)">${uw219.map(optHtml).join('')}</optgroup>` : '',
    uw329.length ? `<optgroup label="32:9 Super-Ultrawide (DLSS-scaled)">${uw329.map(optHtml).join('')}</optgroup>` : '',
    std169.length ? `<optgroup label="16:9 Standard">${std169.map(optHtml).join('')}</optgroup>` : '',
  ]
  return `
    <div class="select-wrap${disabled ? ' disabled' : ''}">
      <select id="${id}" class="select-native" data-option="resolution"${disabled ? ' disabled' : ''}>
        ${groups.join('')}
      </select>
      <span class="select-chevron">${icons.chevron}</span>
    </div>`
}

/** The game asserts at a native render size on Series S, so Native / DLAA is Series X only. */
function isSeriesS(): boolean {
  return (
    config.launch.console === 'series-s' ||
    config.launch.console === 'series-s-1660' ||
    config.launch.console === 'series-s-1660-rt' ||
    config.launch.console === 'series-s-bandaid' ||
    config.launch.console === 'bestia-1' ||
    config.launch.console === 'bestia-2' ||
    config.launch.console === 'bestia-3'
  )
}

/** A setting's choices as this console can take them. */
function choicesFor(key: string, choices: string[]): string[] {
  return key === 'upscaler_mode' && isSeriesS() ? choices.filter(c => c !== 'native') : choices
}

/** On Series S a saved Native / DLAA becomes Quality. */
function dropNativeOnSeriesS(): void {
  if (isSeriesS() && settingValue('upscaler_mode') === 'native') {
    saveTitleSetting('upscaler_mode', 'quality', 'Upscaler Mode (Native is Series X only)')
  }
}

function renderUpscalerModeSelectHtml(id: string, disabled = false): string {
  const def = definitions.get('upscaler_mode')
  const choices = choicesFor('upscaler_mode', def?.choices ?? ['native', 'ultra quality', 'quality', 'balanced', 'performance', 'ultra performance'])
  const current = settingValue('upscaler_mode')
  const opts: [string, string][] = [
    ['default', 'Auto'],
    ...choices.map(c => [c, formatChoiceLabel(c)] as [string, string]),
  ]
  return `
    <div class="select-wrap">
      <select id="${id}" class="select-native" data-setting="upscaler_mode"${disabled ? ' disabled' : ''}>
        ${opts.map(([v, l]) => `<option value="${esc(v)}"${current === v ? ' selected' : ''}>${esc(l)}</option>`).join('')}
      </select>
      <span class="select-chevron">${icons.chevron}</span>
    </div>`
}

/* ============================================================================
 * PLAY VIEW (First-Run 2-Step Setup OR Ready Quick-Launch + Quick Graphics)
 * ============================================================================ */

// The Play/Stop button lives in the footer (updateChrome); the Play page only shows live stats.
function updateHeroButtons(): void {
  updateHeroLiveReadout()
}

function updateHeroLiveReadout(): void {
  const box = el('hero-telemetry')
  if (!box) return
  const show = !!process?.active && process.kind === 'play'
  box.hidden = !show
  if (!show) return

  const elapsedEl = el('telemetry-elapsed')
  const fpsEl = el('telemetry-fps')
  const msEl = el('telemetry-ms')
  const vramEl = el('telemetry-vram')
  if (elapsedEl) {
    elapsedEl.textContent = telemetry.startedAt ? formatDuration(Date.now() - telemetry.startedAt) : '00:00'
  }
  if (fpsEl) {
    fpsEl.innerHTML = telemetry.fps != null ? `${telemetry.fps.toFixed(1)}<small>fps</small>` : '—'
  }
  if (msEl) {
    msEl.innerHTML = telemetry.frameMs != null ? `${telemetry.frameMs.toFixed(1)}<small>ms</small>` : '—'
  }
  if (vramEl) {
    vramEl.innerHTML =
      telemetry.vramUsedMb != null
        ? `${(telemetry.vramUsedMb / 1024).toFixed(1)}<small>GiB</small>`
        : '—'
  }
}

function formatSessionTimestamp(epochMs: number): string {
  const d = new Date(epochMs)
  const now = new Date()
  const sameDay =
    d.getFullYear() === now.getFullYear() &&
    d.getMonth() === now.getMonth() &&
    d.getDate() === now.getDate()
  const hm = d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
  if (sameDay) return `Today ${hm}`
  return `${d.toLocaleDateString([], { month: 'short', day: 'numeric' })} ${hm}`
}

function renderLastSessionCard(): string {
  if (!lastSession || (process?.active && process.kind === 'play')) return ''
  const s = lastSession
  const statusLabel = s.outcome === 'crash' ? 'Crash Detected' : s.outcome === 'stopped' ? 'Stopped' : 'Completed'
  const statusCls = s.outcome === 'crash' ? 'is-bad' : s.outcome === 'stopped' ? 'is-neutral' : 'is-ok'

  const avgFpsVal = s.avgFps != null ? `${s.avgFps.toFixed(1)}<small>fps</small>` : '—'
  const avgFpsSub = s.peakFps != null ? `Peak ${s.peakFps.toFixed(1)} fps` : `${s.samples} samples`

  const low1Val = s.low1Fps != null ? `${s.low1Fps.toFixed(1)}<small>fps</small>` : '—'
  const low1Sub = s.avgFrameMs != null ? `Avg ${s.avgFrameMs.toFixed(1)} ms` : 'Frame pacing'

  const vramVal =
    s.peakVramMb != null
      ? `${(s.peakVramMb / 1024).toFixed(1)}<small>GiB</small>`
      : '—'
  const vramSub =
    s.peakVramMb != null && s.vramBudgetMb != null
      ? `Budget ${(s.vramBudgetMb / 1024).toFixed(1)} GiB`
      : s.peakDraws != null
        ? `Peak ${Math.round(s.peakDraws).toLocaleString()} draws`
        : 'Peak GPU memory'

  const hitchVal = `${s.hitches}`
  const hitchTone = s.hitches === 0 ? 'is-ok' : s.hitches <= 3 ? 'is-warn' : 'is-bad'
  const hitchSub =
    s.avgCpuMs != null
      ? `CPU prep ${s.avgCpuMs.toFixed(1)} ms`
      : s.peakDraws != null
        ? `${Math.round(s.peakDraws).toLocaleString()} draws/frame`
        : s.hitches === 0
          ? 'No slow-frame stalls'
          : 'Slow frames (>100 ms)'

  const crashLine =
    s.outcome === 'crash' && s.exitMessage
      ? `<p class="session-crash-note">${esc(s.exitMessage)}</p>`
      : ''

  return `
    <section class="ui-card session-card${s.outcome === 'crash' ? ' is-crash' : ''}" aria-label="Last gameplay session summary">
      <div class="ui-card-head">
        <div class="ui-card-copy">
          <div class="ui-card-title-row">
            <h2 class="ui-card-title">Last Session</h2>
            <span class="session-status-pill ${statusCls}">${statusLabel}</span>
            <span class="session-meta-inline">${esc(formatSessionTimestamp(s.endedAt))} · ${esc(formatDuration(s.durationMs))}</span>
          </div>
          <p class="ui-card-sub">${esc(s.profile)} · Allan v${esc(s.allanVersion)}</p>
        </div>
        <div class="session-actions">
          <button type="button" class="btn sm ${config.launch.profileGpuPasses ? 'primary' : ''}" data-action="toggle-gpu-profile" title="Profile per-pass D3D12 GPU timings (LARP_CARD_TIMES=1) on the next launch only; auto-resets Off on exit">
            ${icons.spark}<span>${config.launch.profileGpuPasses ? 'GPU Profiler Armed' : 'Profile GPU (1×)'}</span>
          </button>
          <button type="button" class="btn sm ${s.outcome === 'crash' ? 'primary' : ''}" data-action="export-logs" title="Save a sanitized diagnostic .zip with stats, GPU pass breakdown, logs, and settings to share">
            ${icons.download}<span>Export Logs</span>
          </button>
          <button type="button" class="btn sm icon-only ghost" data-action="clear-last-session" title="Dismiss last session stats" aria-label="Dismiss last session stats">
            ${icons.close}
          </button>
        </div>
      </div>
      <div class="session-metrics">
        <div class="session-stat is-accent">
          <span class="session-stat-label">Avg FPS</span>
          <span class="session-stat-val">${avgFpsVal}</span>
          <span class="session-stat-sub">${esc(avgFpsSub)}</span>
        </div>
        <div class="session-stat">
          <span class="session-stat-label">1% Low</span>
          <span class="session-stat-val">${low1Val}</span>
          <span class="session-stat-sub">${esc(low1Sub)}</span>
        </div>
        <div class="session-stat">
          <span class="session-stat-label">Peak VRAM</span>
          <span class="session-stat-val">${vramVal}</span>
          <span class="session-stat-sub">${esc(vramSub)}</span>
        </div>
        <div class="session-stat">
          <span class="session-stat-label">Hitches</span>
          <span class="session-stat-val ${hitchTone}">${hitchVal}</span>
          <span class="session-stat-sub">${esc(hitchSub)}</span>
        </div>
      </div>
      ${crashLine}
    </section>`
}

function updateLastSessionCard(): void {
  const host = el('last-session-host')
  if (host) host.innerHTML = renderLastSessionCard()
}

function updateShaderDrawer(): void {
  const drawer = el('shader-drawer')
  if (!drawer) return
  const show = !!process?.active && process.kind === 'shaders'
  drawer.hidden = !show
  if (!show || !process) return

  const msgEl = el('shader-msg')
  const pctEl = el('shader-pct')
  const track = el('shader-track')
  const fill = el('shader-fill')
  const cTrans = el('shader-c-translated')
  const cCached = el('shader-c-cached')
  const cPipes = el('shader-c-pipelines')
  const cElapsed = el('shader-c-elapsed')
  const cancelBtn = el<HTMLButtonElement>('shader-cancel')

  const done = process.done ?? shaderStats.translated
  const total = process.total ?? shaderStats.total
  const hasDeterminate = done != null && total != null && total > 0
  const pct = hasDeterminate ? Math.min(100, Math.round((Math.min(done, total) / total) * 100)) : null

  if (msgEl) {
    if (hasDeterminate) {
      msgEl.textContent = `Translating shaders · ${done.toLocaleString()} / ${total.toLocaleString()}`
    } else if (!process.message || /^preparing shaders$/i.test(process.message.trim()) || /^starting/i.test(process.message.trim())) {
      msgEl.textContent = 'Scanning game shader archives (~1–2 min on first pass)…'
    } else {
      msgEl.textContent = process.message
    }
  }
  if (cancelBtn) cancelBtn.disabled = stopping

  if (pctEl) pctEl.textContent = pct != null ? `${pct}%` : '…'
  if (track && fill) {
    track.classList.toggle('indeterminate', !hasDeterminate)
    fill.style.width = pct != null ? `${pct}%` : '34%'
  }

  if (cTrans) {
    cTrans.textContent =
      done != null && total != null ? `${done.toLocaleString()} / ${total.toLocaleString()}` : done != null ? done.toLocaleString() : '—'
  }
  if (cCached) cCached.textContent = shaderStats.cached != null ? shaderStats.cached.toLocaleString() : '—'
  if (cPipes) cPipes.textContent = shaderStats.pipelines != null ? shaderStats.pipelines.toLocaleString() : '—'
  if (cElapsed) {
    cElapsed.textContent = telemetry.startedAt ? formatDuration(Date.now() - telemetry.startedAt) : '00:00'
  }
}

function renderFirstRunSetup(): string {
  const step1Done = pathStates.gameDir.state === 'ok'
  const step2Done = pathStates.larpExe.state === 'ok'
  const extraIssue =
    pathStates.dataDir.state !== 'ok'
      ? `Data directory: ${pathStates.dataDir.detail}`
      : pathStates.cacheDir.state !== 'ok'
        ? `Cache directory: ${pathStates.cacheDir.detail}`
        : ''

  return `
    <section class="onboarding-card" aria-label="First-time setup">
      <ol class="setup-steps">
        <li class="setup-step ${step1Done ? 'done' : 'now'}">
          <span class="step-num">${step1Done ? icons.check : '1'}</span>
          <div class="step-copy">
            <strong>Choose your game folder</strong>
            <small class="${pathStates.gameDir.state === 'error' ? 'bad' : ''}">${esc(
              step1Done ? config.paths.gameDir : pathStates.gameDir.state === 'error' ? pathStates.gameDir.detail : 'Folder containing game_scarlett_master.exe',
            )}</small>
          </div>
          <button type="button" class="btn ${step1Done ? 'sm' : 'primary sm'}" data-pick="gameDir">
            ${icons.folder}<span>${step1Done ? 'Change' : 'Choose Folder'}</span>
          </button>
        </li>
        <li class="setup-step ${step2Done ? 'done' : step1Done ? 'now' : ''}">
          <span class="step-num">${step2Done ? icons.check : '2'}</span>
          <div class="step-copy">
            <strong>Locate vodka.exe</strong>
            <small class="${pathStates.larpExe.state === 'error' ? 'bad' : ''}">${esc(
              step2Done ? config.paths.larpExe : pathStates.larpExe.state === 'error' ? pathStates.larpExe.detail : 'Found automatically when placed beside the launcher',
            )}</small>
          </div>
          <button type="button" class="btn ${step2Done ? 'sm' : step1Done ? 'primary sm' : 'sm'}" data-pick="larpExe">
            ${icons.folder}<span>${step2Done ? 'Change' : 'Browse'}</span>
          </button>
        </li>
      </ol>
      ${
        extraIssue
          ? `<div class="setup-extra-issue">
              <span class="dot warn"></span>
              <span>${esc(extraIssue)}</span>
              <button type="button" class="link-btn" data-jump-system="game">Fix in System → Game &amp; Paths</button>
            </div>`
          : ''
      }
    </section>`
}

function renderMfgBannerOnPlay(): string {
  if (!isNvidiaGpu()) return ''
  const stack = dlssFgStackState()
  const fgVal = settingValue('frame_generation')
  const fgActive = fgVal !== 'default' && fgVal !== 'off'
  const genVal = settingValue('frame_generator')
  const usingDlssFg = fgActive && genVal !== 'fsr' && genVal !== 'xess'

  if (!stack.checked) return ''

  if (stack.streamlineReady && stack.mfgReady) {
    const enabled = config.launch.useMfgUnlocker
    return `
      <div class="mfg-inline-bar">
        <div class="mfg-inline-info">
          <span class="dot ${enabled ? 'ok' : 'hollow'}"></span>
          <span>
            <strong>MFG-Unlocker v1.7.3</strong>
            <span class="mfg-inline-sub">${
              enabled
                ? usingDlssFg
                  ? 'Active · DLSS Frame Gen unlocked for RTX 20/30/40'
                  : 'Ready · unlocks DLSS Frame Gen (2×–4×) on RTX 20/30/40'
                : 'Installed but turned off'
            }</span>
          </span>
        </div>
        <div class="mfg-inline-actions">
          ${
            !usingDlssFg
              ? `<button type="button" class="btn sm" data-action="apply-best-preset">Enable DLSS FG 2×</button>`
              : ''
          }
          <label class="switch" title="Toggle built-in MFG-Unlocker">
            <input type="checkbox" data-option="useMfgUnlocker"${enabled ? ' checked' : ''}>
            <span class="switch-track"></span>
          </label>
        </div>
      </div>`
  }

  return `
    <div class="mfg-inline-bar is-missing">
      <div class="mfg-inline-info">
        <span class="dot warn"></span>
        <span>
          <strong>Unlock Native DLSS Frame Generation</strong>
          <span class="mfg-inline-sub">Install Streamline + built-in MFG-Unlocker (RTX 20/30/40) — much cleaner than FSR FG.</span>
        </span>
      </div>
      <div class="mfg-inline-actions">
        <button type="button" class="btn sm primary" data-action="install-dlss-fg">
          ${icons.download}<span>Install &amp; Unlock</span>
        </button>
      </div>
    </div>`
}

function renderXessBannerOnPlay(): string {
  if (!runtimesChecked) return ''
  const up = settingValue('upscaler')
  const fg = settingValue('frame_generation')
  const fgActive = fg !== 'default' && fg !== 'off'
  const gen = settingValue('frame_generator')
  const wantsXess = up === 'xess' || (fgActive && gen === 'xess')
  if (!wantsXess) return ''
  const missing = packages.some(pkg => pkg.id === 'xess' && pkg.status === 'Missing')
  if (!missing) return ''
  const unavailable = !config.paths.larpExe
  const disabled = unavailable || runtimeBusy || isBusyProcess() || updateInstalling
  return `
    <div class="mfg-inline-bar is-missing">
      <div class="mfg-inline-info">
        <span class="dot warn"></span>
        <span>
          <strong>Intel XeSS 3.0.2 Runtime Required</strong>
          <span class="mfg-inline-sub">Download verified Intel XeSS SR + Frame Gen + XeLL DLLs in one click.</span>
        </span>
      </div>
      <div class="mfg-inline-actions">
        <button type="button" class="btn sm primary" data-runtime="xess" data-unavailable="${unavailable}"${disabled ? ' disabled' : ''}>
          ${icons.download}<span>Install XeSS</span>
        </button>
      </div>
    </div>`
}

function renderQuickGraphicsInner(): string {
  const up = settingValue('upscaler')
  const fg = settingValue('frame_generation')
  const fgOff = fg === 'default' || fg === 'off'
  const gen = settingValue('frame_generator')
  const saveInfo = activeSaveProfileSummary()
  const saveLive =
    saveInfo && saveInfo.fileCount > 0
      ? `Active slot: ${saveInfo.fileCount} file${saveInfo.fileCount === 1 ? '' : 's'} (${formatBytes(saveInfo.totalBytes)}) · Portable .allansave export & import.`
      : 'Auto-backs up saves in save-profiles/ · Portable .allansave export & import.'
  const resSummary = dlssRenderScaleSummary(config.launch.resolution)
  const fgNote =
    !fgOff && gen === 'xess' && !isIntelGpu()
      ? 'Intel XeSS runs at 2× on NVIDIA/AMD (3×/4× require Intel Arc).'
      : !fgOff && gen === 'fsr'
        ? 'AMD FSR inserts 1 generated frame (2×) on any GPU.'
        : ''

  const row = (
    helpKey: string,
    label: string,
    fallbackDesc: string,
    control: string,
    impactsHtml = '',
    liveNote = '',
    inlineTag = '',
  ): string => `
      <div class="quick-item">
        <div class="quick-copy">
          <div class="quick-label-row">
            ${renderInfoTrigger(helpKey, label, fallbackDesc, liveNote)}
            <span class="quick-label">${label}</span>
            ${inlineTag ? `<span class="setting-inline-note">${esc(inlineTag)}</span>` : ''}
            ${impactsHtml}
          </div>
        </div>
        <div class="quick-pair">${control}</div>
      </div>`

  const saveTag =
    saveInfo && saveInfo.fileCount > 0
      ? `${saveInfo.fileCount} file${saveInfo.fileCount === 1 ? '' : 's'} · ${formatBytes(saveInfo.totalBytes)}`
      : ''

  return `
    <div class="quick-grid">
      ${row(
        'autoConfig',
        'Hardware Auto-Config',
        'Builds a personalized, flicker-free profile from your GPU, VRAM, and CPU.',
        `<div class="path-inline">
          <button type="button" class="btn sm" data-action="auto-config-balanced">Balanced</button>
          <button type="button" class="btn sm primary" data-action="auto-config-high-fps">High FPS</button>
        </div>`,
      )}
      ${row(
        'console',
        'Console profile',
        'Console & 1660 presets plus Bestia 1 (RT Turbo + RR), Bestia 2 (Hybrid Zero-RT 2.0 + SSR), and Bestia 3 (Max FPS Overdrive).',
        renderSegmentedHtml('option', 'console', config.launch.console, [
          { value: 'series-s', label: 'Series S' },
          { value: 'series-s-1660', label: '1660 No-RT' },
          { value: 'series-s-1660-rt', label: '1660 RT' },
          { value: 'series-s-bandaid', label: 'Bandaid CPU' },
          { value: 'series-x', label: 'Series X' },
          { value: 'bestia-1', label: 'Bestia 1' },
          { value: 'bestia-2', label: 'Bestia 2' },
          { value: 'bestia-3', label: 'Bestia 3' },
        ]),
        renderImpactBadges('console', config.launch.console),
      )}
      ${row(
        'saveProfile',
        'Savegame profile',
        'Switches between 3 independent story save slots with automatic backups and portable .allansave export/import.',
        renderSegmentedHtml('option', 'saveProfile', config.launch.saveProfile || 'default', [
          { value: 'default', label: 'Default' },
          { value: 'profile-2', label: 'Profile 2' },
          { value: 'profile-3', label: 'Profile 3' },
        ]) +
          `<button type="button" class="btn sm" data-action="export-savegame" title="Export active savegame profile as a verified .allansave file">${icons.upload}<span>Export</span></button>` +
          `<button type="button" class="btn sm" data-action="import-savegame" title="Import a .allansave or .zip savegame archive into the active profile (existing saves backed up first)">${icons.download}<span>Import</span></button>`,
        '',
        saveLive,
        saveTag,
      )}
      ${row(
        'resolution',
        'Resolution',
        resSummary,
        renderResolutionSelectHtml('quick-resolution', false),
        renderImpactBadges('resolution', config.launch.resolution),
        resSummary,
      )}
      ${row(
        'upscaler',
        t('Upscaler'),
        t('Draws at a lower resolution and upscales the picture.'),
        renderSegmentedHtml('setting', 'upscaler', up, segmentedTitleControls.upscaler) +
          renderUpscalerModeSelectHtml('quick-upscaler-mode', up === 'off'),
        renderImpactBadges('upscaler', up),
      )}
      ${row(
        'frame_generation',
        t('Frame generation'),
        'Inserts generated frames between rendered ones.',
        renderSegmentedHtml('setting', 'frame_generation', fg, frameGenerationOptions()) +
          renderSegmentedHtml('setting', 'frame_generator', gen, segmentedTitleControls.frame_generator, fgOff),
        renderImpactBadges('frame_generation', fg),
        fgNote,
      )}
      ${row(
        'frame_rate',
        'FPS cap',
        'Highest frame rate the game runs at.',
        renderSegmentedHtml('setting', 'frame_rate', settingValue('frame_rate'), segmentedTitleControls.frame_rate),
        renderImpactBadges('frame_rate', settingValue('frame_rate')),
      )}
      ${row(
        'cacheDir',
        'Shader cache folder',
        'Pick a cache folder or an original VODKA folder to auto-reuse its shaders & pipeline blobs.',
        `<div class="path-inline">
          <span class="path-inline-val" title="${esc(config.paths.cacheDir)}">${esc(config.paths.cacheDir ? baseName(config.paths.cacheDir) : 'Default')}</span>
          <button type="button" class="btn sm" data-pick="cacheDir">${icons.folder}<span>Browse</span></button>
        </div>`,
      )}
    </div>
    ${renderXessBannerOnPlay()}
    ${renderMfgBannerOnPlay()}`
}

function renderPlaySummaryStrip(): string {
  const consoleLabel =
    config.launch.console === 'series-s-1660'
      ? '1660 No-RT (S)'
      : config.launch.console === 'series-s-1660-rt'
        ? '1660 RT On (S)'
        : config.launch.console === 'series-s-bandaid'
          ? 'Bandaid CPU (S)'
          : config.launch.console === 'bestia-1'
            ? 'Bestia 1 (RT+RR)'
            : config.launch.console === 'bestia-2'
              ? 'Bestia 2 (Zero-RT 2.0)'
              : config.launch.console === 'bestia-3'
                ? 'Bestia 3 (Max FPS)'
                : config.launch.console === 'series-x'
                  ? 'Series X'
                  : 'Series S'

  const res = config.launch.resolution
  const up = settingValue('upscaler')
  const mode = settingValue('upscaler_mode')
  const resShort = (() => {
    const m = /^(\d+)[xX](\d+)$/.exec(res.trim())
    if (!m) return config.launch.ultrawide ? 'Native Ultrawide' : 'Auto (Desktop)'
    const ow = Number(m[1])
    const oh = Number(m[2])
    if (up === 'off') return `${ow}×${oh} Native`
    const scales: Record<string, number> = {
      native: 1.0,
      'near-native': 0.92,
      'ultra+': 0.85,
      'ultra quality': 0.77,
      quality: 0.6667,
      balanced: 0.58,
      performance: 0.5,
      'ultra performance': 0.3333,
    }
    const sc = scales[mode] ?? 0.6667
    const snap = (out: number) => Math.max(1, Math.min(Math.floor(out / 16), Math.floor((out * sc) / 16 + 0.5))) * 16
    return `${ow}×${oh} → ${snap(ow)}×${snap(oh)}`
  })()

  const fg = settingValue('frame_generation')
  const upShort = (() => {
    if (config.launch.anrFrameGeneration !== 'off') return `ANR ${config.launch.anrFrameGeneration.toUpperCase()} FG`
    if (config.launch.xessFrameGeneration !== 'off') return `XeSS ${config.launch.xessFrameGeneration.toUpperCase()} FG`
    const upName = up === 'fsr' ? 'FSR' : up === 'xess' ? 'XeSS' : up === 'native' ? 'Native-FG' : 'DLSS'
    const upPart = up === 'off' ? 'No Upscaler' : `${upName} ${formatChoiceLabel(mode === 'default' ? 'quality' : mode)}`
    const fgPart = fg !== 'default' && fg !== 'off' ? ` · ${fg.toUpperCase()} FG` : ''
    return upPart + fgPart
  })()

  const vramLabel =
    config.launch.vramGuard === 'off'
      ? 'Off'
      : `${formatChoiceLabel(config.launch.vramGuard)}${config.launch.offloadColdL0 ? ' + L0' : ''}`

  return `
    <div class="profile-strip" aria-label="Active configuration summary">
      <button type="button" class="profile-chip" data-jump-settings="graphics" title="Edit console profile">
        <span class="profile-chip-k">Profile</span>
        <span class="profile-chip-v">${esc(consoleLabel)}</span>
      </button>
      <button type="button" class="profile-chip" data-jump-settings="graphics" title="Edit display resolution">
        <span class="profile-chip-k">Output → Render</span>
        <span class="profile-chip-v">${esc(resShort)}</span>
      </button>
      <button type="button" class="profile-chip" data-jump-settings="upscaling" title="Edit upscaling and frame generation">
        <span class="profile-chip-k">Upscaling &amp; FG</span>
        <span class="profile-chip-v">${esc(upShort)}</span>
      </button>
      <button type="button" class="profile-chip" data-jump-settings="graphics" title="Edit VRAM guard and memory offload">
        <span class="profile-chip-k">VRAM Guard</span>
        <span class="profile-chip-v">${esc(vramLabel)}</span>
      </button>
    </div>`
}

function updateQuickGraphics(): void {
  const strip = el('play-profile-strip')
  if (strip) strip.innerHTML = renderPlaySummaryStrip()
  const host = el('quick-graphics-body')
  if (host) host.innerHTML = renderQuickGraphicsInner()
  updateChrome()
}

function renderFactsBarInner(): string {
  const gpuShort = compactGpuName(hardware?.gpu)
  const vram = hardware?.vramBytes != null ? formatBytes(hardware.vramBytes) : ''
  const gpuLine = vram ? `${gpuShort} · ${vram}` : gpuShort
  const gameName = config.paths.gameDir ? baseName(config.paths.gameDir) : 'Not set'
  const verifiedCount = packages.filter(p => p.status === 'Verified').length
  const totalCount = packages.length || 9
  const rtOk = runtimesChecked && verifiedCount === totalCount
  const rtLabel = !runtimesChecked
    ? 'Checking runtimes…'
    : rtOk
      ? `${verifiedCount}/${totalCount} runtimes verified`
      : `${totalCount - verifiedCount} runtime${totalCount - verifiedCount === 1 ? '' : 's'} missing`

  return `
    <span class="fact-item" title="${esc(hardware?.gpu ?? '')}">
      <span class="dot ok"></span>
      <span>${esc(gpuLine)}</span>
    </span>
    <button type="button" class="fact-item clickable" data-jump-system="game" title="${esc(config.paths.gameDir)}">
      ${icons.folder}
      <span>${esc(gameName)}</span>
    </button>
    <button type="button" class="fact-item clickable" data-jump-system="runtimes">
      <span class="dot ${!runtimesChecked ? 'hollow' : rtOk ? 'ok' : 'warn'}"></span>
      <span>${esc(rtLabel)}</span>
    </button>`
}

function updateFactsBar(): void {
  const bar = el('play-facts')
  if (bar) bar.innerHTML = renderFactsBarInner()
}

function renderPlay(): string {
  if (!ready) {
    return `
      <div class="play-stack">
        ${renderFirstRunSetup()}
        <footer class="facts-bar" id="play-facts">${renderFactsBarInner()}</footer>
      </div>`
  }

  return `
    <div class="play-stack">
      <section class="live-panel" id="hero-telemetry" aria-label="Live game stats" hidden>
        <div class="live-stat">
          <span class="live-stat-label">Frame rate</span>
          <span class="live-stat-val" id="telemetry-fps">—</span>
        </div>
        <div class="live-stat">
          <span class="live-stat-label">Frame time</span>
          <span class="live-stat-val" id="telemetry-ms">—</span>
        </div>
        <div class="live-stat">
          <span class="live-stat-label">VRAM</span>
          <span class="live-stat-val" id="telemetry-vram">—</span>
        </div>
        <div class="live-stat">
          <span class="live-stat-label">Session</span>
          <span class="live-stat-val" id="telemetry-elapsed">00:00</span>
        </div>
      </section>
        <div class="shader-drawer" id="shader-drawer" aria-label="Shader preparation" hidden>
          <div class="shader-drawer-top">
            <div class="shader-drawer-title">
              <span class="dot live"></span>
              <span>Preparing Shaders</span>
              <span class="shader-drawer-msg" id="shader-msg">Starting…</span>
            </div>
            <div class="shader-drawer-right">
              <span class="shader-pct" id="shader-pct">…</span>
              <button type="button" class="btn sm" id="shader-cancel" data-action="stop-process">Cancel</button>
            </div>
          </div>
          <div class="progress-track indeterminate" id="shader-track" role="progressbar" aria-label="Shader preparation progress">
            <div class="progress-fill" id="shader-fill"></div>
          </div>
          <dl class="shader-counters">
            <div class="shader-counter"><dt>Translated</dt><dd id="shader-c-translated">—</dd></div>
            <div class="shader-counter"><dt>Cached</dt><dd id="shader-c-cached">—</dd></div>
            <div class="shader-counter"><dt>Pipelines</dt><dd id="shader-c-pipelines">—</dd></div>
            <div class="shader-counter"><dt>Elapsed</dt><dd id="shader-c-elapsed">00:00</dd></div>
          </dl>
        </div>

      <div id="play-profile-strip">${renderPlaySummaryStrip()}</div>
      <div id="last-session-host">${renderLastSessionCard()}</div>

      <section class="ui-card quick-card" aria-label="Quick graphics settings">
        <div class="ui-card-head">
          <div class="ui-card-copy">
            <h2 class="ui-card-title">Quick Settings</h2>
            <p class="ui-card-sub">Most-used launch controls · changes auto-save immediately.</p>
          </div>
          <button type="button" class="link-btn" data-jump-settings="graphics">
            <span>All settings</span>${icons.arrowRight}
          </button>
        </div>
        <div id="quick-graphics-body">${renderQuickGraphicsInner()}</div>
      </section>

      <footer class="facts-bar" id="play-facts">${renderFactsBarInner()}</footer>
    </div>`
}

/* ============================================================================
 * FLOATING `!` INFO POPOVER + UI MODE & SUB-TAB HELPERS
 * ============================================================================ */

function setUiMode(next: UiMode): void {
  if (uiMode === next) return
  uiMode = next
  try {
    localStorage.setItem(UI_MODE_KEY, next)
  } catch {
    // ignore storage failures
  }
  if (uiMode === 'simple' && settingsTab === 'advanced') {
    settingsTab = 'graphics'
  }
  hideInfoPopover(true)
  if (tab === 'Settings') {
    renderPane()
  } else {
    updateChrome()
  }
}

function openGraphicsSubTab(sub: SettingsTab, clearSearch = true): void {
  capturingBind = null
  if (clearSearch) {
    search = ''
    const g = el<HTMLInputElement>('global-search')
    if (g) g.value = ''
  }
  if (sub === 'advanced' && uiMode === 'simple') {
    uiMode = 'advanced'
    try {
      localStorage.setItem(UI_MODE_KEY, 'advanced')
    } catch {
      // ignore
    }
  }
  settingsTab = sub
  if (tab === 'Settings') {
    renderPane()
    const canvas = el('canvas')
    if (canvas) canvas.scrollTop = 0
  } else {
    selectTab('Settings')
  }
}

function openControlsSubTab(sub: ControlsTab): void {
  capturingBind = null
  controlsTab = sub
  if (tab === 'Controls') {
    renderPane()
    const canvas = el('canvas')
    if (canvas) canvas.scrollTop = 0
    if (sub === 'mods') void refreshMods()
  } else {
    selectTab('Controls')
  }
}

function openSystemSubTab(sub: SystemTab): void {
  capturingBind = null
  systemTab = sub
  if (tab === 'System') {
    renderPane()
    const canvas = el('canvas')
    if (canvas) canvas.scrollTop = 0
    if (sub === 'setup') void refreshSetup()
    if (sub === 'runtimes' && !runtimeBusy) void refreshRuntimes()
  } else {
    selectTab('System')
  }
}

function currentValueForHelp(key: string): unknown {
  if (key === 'resolution') return config?.launch?.resolution
  if (config?.launch && key in config.launch) {
    return config.launch[key as keyof LaunchOptions]
  }
  if (definitions.has(key)) return settingValue(key)
  return undefined
}

function renderInfoTrigger(key: string, label: string, fallbackDesc = '', liveNote = ''): string {
  return `<button type="button" class="info-trigger" data-info-key="${esc(key)}" data-info-label="${esc(label)}" data-info-desc="${esc(fallbackDesc)}"${liveNote ? ` data-info-live="${esc(liveNote)}"` : ''} aria-label="About ${esc(label)}" aria-haspopup="dialog" aria-expanded="false">${icons.exclaim}</button>`
}

function hideInfoPopover(force = false): void {
  window.clearTimeout(popoverShowTimer)
  window.clearTimeout(popoverHideTimer)
  if (!force && popoverPinned) return
  popoverPinned = false
  if (popoverAnchor) {
    popoverAnchor.setAttribute('aria-expanded', 'false')
    popoverAnchor.classList.remove('is-open')
    popoverAnchor = null
  }
  const pop = el('info-popover')
  if (pop) {
    pop.hidden = true
    pop.classList.remove('is-visible', 'is-pinned')
  }
}

function positionInfoPopover(trigger: HTMLButtonElement): void {
  const pop = el('info-popover')
  if (!pop || pop.hidden) return
  const rect = trigger.getBoundingClientRect()
  const vw = window.innerWidth
  const vh = window.innerHeight
  const pad = 12
  const gap = 8

  pop.style.left = '0px'
  pop.style.top = '0px'
  const popRect = pop.getBoundingClientRect()

  let left = rect.left
  if (left + popRect.width > vw - pad) {
    left = vw - pad - popRect.width
  }
  if (left < pad) left = pad

  let top = rect.bottom + gap
  if (top + popRect.height > vh - pad) {
    const above = rect.top - gap - popRect.height
    if (above >= pad) {
      top = above
    } else {
      top = Math.max(pad, vh - pad - popRect.height)
    }
  }

  pop.style.left = `${Math.round(left)}px`
  pop.style.top = `${Math.round(top)}px`
}

function showInfoPopover(trigger: HTMLButtonElement, pin: boolean): void {
  const pop = el('info-popover')
  if (!pop) return
  window.clearTimeout(popoverHideTimer)
  window.clearTimeout(popoverShowTimer)

  if (popoverAnchor && popoverAnchor !== trigger) {
    popoverAnchor.setAttribute('aria-expanded', 'false')
    popoverAnchor.classList.remove('is-open')
  }

  const key = trigger.dataset.infoKey || ''
  const label = trigger.dataset.infoLabel || key
  const fallbackDesc = trigger.dataset.infoDesc || ''
  const liveNote = trigger.dataset.infoLive || ''
  const rawVal = currentValueForHelp(key)
  const help = getSettingHelp(key, fallbackDesc, rawVal)
  const dim = getFieldDimState(key)
  const impacts = renderImpactBadges(key, rawVal)
  const advTag = help.advanced ? '<span class="setting-badge is-adv">Advanced</span>' : ''

  pop.innerHTML = `
    <div class="info-popover-head">
      <div class="info-popover-title-row">
        <strong class="info-popover-title">${esc(label)}</strong>
        ${advTag}
      </div>
      ${pin ? `<button type="button" class="info-popover-close" data-action="close-popover" aria-label="Close help">${icons.close}</button>` : ''}
    </div>
    ${impacts ? `<div class="info-popover-impacts">${impacts}</div>` : ''}
    ${dim.disabled && dim.offHint ? `<div class="info-popover-note is-locked">${esc(dim.offHint)}</div>` : ''}
    ${liveNote && !(dim.disabled && dim.offHint) ? `<div class="info-popover-note">${esc(liveNote)}</div>` : ''}
    <div class="info-popover-body">
      <div class="info-popover-sec">
        <span class="info-popover-k">What it does</span>
        <p>${esc(help.what)}</p>
      </div>
      <div class="info-popover-sec">
        <span class="info-popover-k">How it helps</span>
        <p>${esc(help.helps)}</p>
      </div>
      <div class="info-popover-sec">
        <span class="info-popover-k">Recommended for</span>
        <p>${esc(help.recommended)}</p>
      </div>
    </div>`

  popoverAnchor = trigger
  popoverPinned = pin
  trigger.setAttribute('aria-expanded', 'true')
  trigger.classList.add('is-open')
  pop.hidden = false
  pop.classList.toggle('is-pinned', pin)
  positionInfoPopover(trigger)
  pop.classList.add('is-visible')
}

/* ============================================================================
 * SETTINGS VIEW (Downhill Revived Style: Clean Tabs, Flat Rows, Auto-Save)
 * ============================================================================ */

function renderImpactBadges(key: string, currentValue: unknown): string {
  const impacts = getSettingImpacts(key, currentValue)
  if (!impacts.length) return ''
  return impacts
    .map(imp => {
      const sign = imp.effect === 'pos' ? '+' : '−'
      const cls = `impact-pill is-${imp.effect}${imp.active ? '' : ' is-preview'}`
      return `<span class="${cls}" title="${esc(imp.tip)}">${sign}${imp.target}</span>`
    })
    .join('')
}

function renderSettingBadges(key: string, disabled: boolean, currentValue?: unknown, showAdvChip = false): string {
  const out: string[] = []
  const impacts = renderImpactBadges(key, currentValue)
  if (impacts) out.push(impacts)
  if (disabled) {
    out.push('<span class="setting-badge is-locked">Locked</span>')
  }
  if (experimentalSettingKeys.has(key)) {
    out.push('<span class="setting-badge is-exp">Experimental</span>')
  }
  if (showAdvChip) {
    out.push('<span class="setting-badge is-adv">Advanced</span>')
  }
  return out.join('')
}

function renderTitleSettingRow(def: Definition, showAdvChip = false): string {
  const isRes = def.launchOnly && def.key === 'resolution'
  const current = isRes ? config.launch.resolution : settingValue(def.key)
  const modified = isRes ? isLaunchModified('resolution') : isTitleModified(def.key)
  const dim = getFieldDimState(def.key)
  const id = 'setting-' + def.key
  const desc = isRes
    ? dlssRenderScaleSummary(config.launch.resolution)
    : friendlyDescriptions[def.key] ?? def.description
  const liveNote = isRes ? dlssRenderScaleSummary(config.launch.resolution) : ''

  let controlHtml = ''
  let cellClass = 'setting-control-cell'

  if (!isRes && (def.key === 'upscaler_sharpening' || def.key === 'gamma')) {
    const sl = formatSliderReadout(def.key, current)
    controlHtml = `
      <div class="slider-control">
        <input type="range" id="${id}" class="slider-input ${sl.isDefault ? 'is-default' : ''}"
          data-slider="${esc(def.key)}" min="${sl.min}" max="${sl.max}" step="1" value="${sl.index}"
          style="--fill:${sl.pct}%" aria-label="${esc(def.label)}"${dim.disabled ? ' disabled' : ''}>
        <span class="slider-readout ${sl.isDefault ? 'is-default' : ''}" id="slider-readout-${esc(def.key)}">${esc(sl.text)}</span>
      </div>`
  } else if (!isRes && segmentedTitleControls[def.key]) {
    const segOptions = def.key === 'frame_generation' ? frameGenerationOptions() : segmentedTitleControls[def.key]
    controlHtml = renderSegmentedHtml('setting', def.key, current, segOptions, dim.disabled)
  } else if (!isRes && isBinarySwitchDef(def)) {
    controlHtml = renderSegmentedHtml(
      'setting',
      def.key,
      current,
      [
        { value: 'default', label: 'Auto' },
        { value: 'off', label: 'Off' },
        { value: 'on', label: 'On' },
      ],
      dim.disabled,
    )
  } else if (isRes) {
    cellClass += ' wide'
    controlHtml = renderResolutionSelectHtml(id, dim.disabled)
  } else {
    cellClass += ' wide'
    const defaultLabel = def.defaultDetail
      ? `Auto (${formatChoiceLabel(def.defaultDetail)})`
      : 'Auto'
    const opts: [string, string][] = [
      ['default', defaultLabel],
      ...choicesFor(def.key, def.choices).map(choice => [choice, t(formatChoiceLabel(choice))] as [string, string]),
    ]
    const attr = isRes ? 'data-option="resolution"' : `data-setting="${esc(def.key)}"`
    controlHtml = `
      <div class="select-wrap">
        <select id="${id}" class="select-native" ${attr}${dim.disabled ? ' disabled' : ''}>
          ${opts.map(([v, l]) => `<option value="${esc(v)}"${current === v ? ' selected' : ''}>${esc(l)}</option>`).join('')}
        </select>
        <span class="select-chevron">${icons.chevron}</span>
      </div>`
  }

  return `
    <div class="setting-row ${modified ? 'is-modified' : ''} ${dim.disabled ? 'is-dimmed' : ''}" data-row-key="${esc(def.key)}">
      <div class="setting-info">
        <div class="setting-label-row">
          ${renderInfoTrigger(def.key, def.label, t(desc), liveNote)}
          <label class="setting-label" for="${id}">${esc(def.label)}</label>
          ${renderSettingBadges(def.key, dim.disabled, current, showAdvChip)}
          <span class="mod-dot" title="Modified from default"></span>
        </div>
      </div>
      <div class="${cellClass}">
        <button type="button" class="btn sm icon-only ghost revert-btn"
          data-revert-kind="${isRes ? 'option' : 'setting'}" data-revert-key="${esc(def.key)}"
          title="Reset ${esc(t(def.label))}" aria-label="Reset ${esc(t(def.label))}"${dim.disabled ? ' disabled' : ''}>${icons.revert}</button>
        ${controlHtml}
      </div>
    </div>`
}

function renderLaunchFieldRow(field: LaunchFieldMeta, showAdvChip = false): string {
  if (
    (field.key === 'rtBypassGiIntensity' ||
      field.key === 'rtBypassHdrClamp' ||
      field.key === 'skipRtBuild') &&
    config.launch.rtBypass === 'off'
  ) {
    return ''
  }
  if (field.key === 'framePacingOffsetMs' && config.launch.framePacing !== 'stepped') {
    return ''
  }
  const id = field.control === 'dll' ? 'path-mfgUnlocker' : 'option-' + field.key
  const val = config.launch[field.key]
  const modified = isLaunchModified(field.key)
  const dim = getFieldDimState(field.key)

  let liveNote = ''
  let extraAction = ''

  if (field.key === 'useMfgUnlocker' && !dim.disabled) {
    const stack = dlssFgStackState()
    if (stack.checked) {
      if (stack.streamlineReady && stack.mfgReady) {
        liveNote = 'MFG-Unlocker v1.7.3 verified — unlocks native DLSS Frame Gen (2×–4×) on RTX 20/30/40.'
      } else {
        liveNote = 'Requires NVIDIA Streamline + MFG-Unlocker runtimes to unlock DLSS Frame Gen on RTX 20/30/40.'
        extraAction = `<button type="button" class="btn sm primary" data-action="install-dlss-fg">${icons.download}<span>Install</span></button>`
      }
    }
  } else if (field.key === 'saveProfile') {
    const info = activeSaveProfileSummary()
    if (info && info.fileCount > 0) {
      liveNote = `Active slot: ${info.fileCount} file${info.fileCount === 1 ? '' : 's'} (${formatBytes(info.totalBytes)}).`
    }
  }

  if (field.control === 'dll') {
    const strVal = String(val ?? '')
    return `
      <div class="setting-row is-path-row ${modified ? 'is-modified' : ''}" data-row-key="${esc(field.key)}">
        <div class="setting-path-head">
          <div class="setting-info">
            <div class="setting-label-row">
              ${renderInfoTrigger(field.key, field.label, field.description, liveNote)}
              <label class="setting-label" for="${id}">${esc(field.label)}</label>
              ${showAdvChip ? '<span class="setting-badge is-adv">Advanced</span>' : ''}
              <span class="mod-dot" title="Modified from default"></span>
            </div>
          </div>
          <button type="button" class="btn sm icon-only ghost revert-btn"
            data-revert-kind="option" data-revert-key="${esc(field.key)}"
            title="Clear ${esc(field.label)}" aria-label="Clear ${esc(field.label)}">${icons.revert}</button>
        </div>
        <div class="path-input-group">
          <input class="input" id="${id}" data-path="mfgUnlocker" spellcheck="false"
            value="${esc(strVal)}" placeholder="Auto · uses built-in mfg/MFGUnlocker.dll" title="${esc(strVal)}">
          ${strVal ? `<button type="button" class="btn sm icon-only ghost" data-clear-path="mfgUnlocker" title="Clear override" aria-label="Clear override">${icons.close}</button>` : ''}
          <button type="button" class="btn sm" data-pick="mfgUnlocker">${icons.folder}<span>Browse</span></button>
        </div>
      </div>`
  }

  let controlHtml = ''
  let cellClass = 'setting-control-cell'

  if (field.control === 'segmented' && field.choices) {
    const saveActions =
      field.key === 'saveProfile'
        ? `<button type="button" class="btn sm" data-action="export-savegame" title="Export active savegame profile (.allansave)">${icons.upload}<span>Export</span></button><button type="button" class="btn sm" data-action="import-savegame" title="Import .allansave / .zip into active profile">${icons.download}<span>Import</span></button>`
        : ''
    controlHtml =
      renderSegmentedHtml(
        'option',
        field.key,
        String(val),
        field.choices.map(([v, l]) => ({ value: v, label: l })),
        dim.disabled,
      ) + saveActions
  } else if (field.control === 'select' && field.choices) {
    cellClass += ' wide'
    controlHtml = `
      <div class="select-wrap">
        <select id="${id}" class="select-native" data-option="${esc(field.key)}"${dim.disabled ? ' disabled' : ''}>
          ${field.choices.map(([v, l]) => `<option value="${esc(v)}"${String(val) === v ? ' selected' : ''}>${esc(t(l))}</option>`).join('')}
        </select>
        <span class="select-chevron">${icons.chevron}</span>
      </div>`
  } else if (field.control === 'toggle') {
    controlHtml = `
      ${extraAction}
      <label class="switch">
        <input id="${id}" type="checkbox" data-option="${esc(field.key)}"${val ? ' checked' : ''}${dim.disabled ? ' disabled' : ''}>
        <span class="switch-track"></span>
      </label>`
  } else if (field.control === 'slider') {
    const min = field.min ?? 0
    const max = field.max ?? 1
    const step = field.step ?? 0.01
    const numVal = typeof val === 'number' && Number.isFinite(val) ? val : min
    const clamped = Math.min(max, Math.max(min, numVal))
    const pct = max > min ? Math.max(0, Math.min(100, ((clamped - min) / (max - min)) * 100)) : 0
    const formatted = Number(clamped.toFixed(3))
    controlHtml = `
      <div class="kb-sens-control">
        <input type="range" class="range" data-option-range="${esc(field.key)}"
          min="${min}" max="${max}" step="${step}" value="${formatted}" style="--fill:${pct}%"${dim.disabled ? ' disabled' : ''}>
        <input id="${id}" type="number" class="input num" data-option="${esc(field.key)}"
          min="${min}" max="${max}" step="${step}" value="${formatted}"${dim.disabled ? ' disabled' : ''}>
      </div>`
  } else {
    cellClass += ' num-cell'
    controlHtml = `
      <div class="num-wrap ${field.unit ? 'has-unit' : ''}">
        <input id="${id}" class="input" type="number" data-option="${esc(field.key)}"
          value="${val == null ? '' : esc(val)}"
          ${field.min != null ? `min="${field.min}"` : ''}
          ${field.max != null ? `max="${field.max}"` : ''}
          step="${field.control === 'integer' ? '1' : 'any'}"
          placeholder="${esc(t(field.placeholder ?? ''))}"${dim.disabled ? ' disabled' : ''}>
        ${field.unit ? `<span class="num-unit">${esc(field.unit)}</span>` : ''}
      </div>`
  }

  return `
    <div class="setting-row ${modified ? 'is-modified' : ''} ${dim.disabled ? 'is-dimmed' : ''}" data-row-key="${esc(field.key)}">
      <div class="setting-info">
        <div class="setting-label-row">
          ${renderInfoTrigger(field.key, field.label, field.description, liveNote)}
          <label class="setting-label" for="${id}">${esc(field.label)}</label>
          ${renderSettingBadges(field.key, dim.disabled, val, showAdvChip)}
          <span class="mod-dot" title="Modified from default"></span>
        </div>
      </div>
      <div class="${cellClass}">
        <button type="button" class="btn sm icon-only ghost revert-btn"
          data-revert-kind="option" data-revert-key="${esc(field.key)}"
          title="Reset ${esc(t(field.label))}" aria-label="Reset ${esc(t(field.label))}"${dim.disabled ? ' disabled' : ''}>${icons.revert}</button>
        ${controlHtml}
      </div>
    </div>`
}

function renderPathSettingRow(key: keyof Paths): string {
  const field = pathFields.find(f => f.key === key)!
  const val = config.paths[key]
  const st = pathStates[key]
  const dotCls = st.state === 'ok' ? 'ok' : st.state === 'optional' ? 'hollow' : 'warn'
  const stateCls = st.state === 'ok' ? 'ok' : st.state === 'optional' ? '' : 'warn'
  const clearBtn =
    field.optional && val
      ? `<button type="button" class="btn sm icon-only ghost" data-clear-path="${field.key}" title="Clear ${esc(field.label)}" aria-label="Clear ${esc(field.label)}">${icons.close}</button>`
      : ''

  return `
    <div class="setting-row is-path-row" data-path-row="${field.key}">
      <div class="setting-path-head">
        <div class="setting-info">
          <div class="setting-label-row">
            ${renderInfoTrigger(field.key, field.label, field.help)}
            <span class="dot ${dotCls}" id="path-dot-${field.key}"></span>
            <label class="setting-label" for="path-${field.key}">${esc(field.label)}</label>
            <span class="path-state-inline ${stateCls}" id="path-state-${field.key}">${esc(st.detail)}</span>
          </div>
        </div>
      </div>
      <div class="path-input-group">
        <input class="input" id="path-${field.key}" data-path="${field.key}" spellcheck="false"
          value="${esc(val)}" placeholder="${esc(field.help)}" title="${esc(val)}">
        ${clearBtn}
        <button type="button" class="btn sm" data-pick="${field.key}">${icons.folder}<span>Browse</span></button>
      </div>
    </div>`
}

function renderFieldByKey(key: string, showAdvChip = false): string {
  const def = definitions.get(key)
  if (def) return renderTitleSettingRow(def, showAdvChip)
  const lf = launchFields.find(f => f.key === key)
  if (lf) return renderLaunchFieldRow(lf, showAdvChip)
  return ''
}

function renderUpscalingCallout(): string {
  const nvidia = isNvidiaGpu()
  const stack = dlssFgStackState()

  if (!nvidia) {
    return `
      <div class="callout" role="note">
        <div class="callout-body">
          <span class="callout-icon">${icons.info}</span>
          <p class="callout-text">
            <strong>Recommended Setup:</strong> Enable <strong>FSR Quality</strong> and <strong>FSR 2× Frame Generation</strong> for smooth 60+ FPS on AMD and Intel GPUs.
          </p>
        </div>
        <div class="callout-actions">
          <button type="button" class="btn sm primary" data-action="apply-best-preset">Apply FSR 2× Setup</button>
        </div>
      </div>`
  }

  const needsInstall = stack.checked && (!stack.streamlineReady || !stack.mfgReady)
  return `
    <div class="callout" role="note">
      <div class="callout-body">
        <span class="callout-icon">${icons.spark}</span>
        <p class="callout-text">
          <strong>Native DLSS Frame Gen (RTX 20/30/40/50):</strong> Built-in <strong>MFG-Unlocker v1.7.3</strong> unlocks NVIDIA Streamline DLSS Frame Generation (2×–4×) + Reflex with far cleaner image quality than FSR Frame Gen.
        </p>
      </div>
      <div class="callout-actions">
        ${
          needsInstall
            ? `<button type="button" class="btn sm primary" data-action="install-dlss-fg">${icons.download}<span>Install DLSS FG + MFG</span></button>`
            : ''
        }
        <button type="button" class="btn sm ${needsInstall ? '' : 'primary'}" data-action="apply-best-preset">Apply Best RTX Setup</button>
      </div>
    </div>`
}

function renderDlssRuntimeCallouts(): string {
  if (!runtimesChecked) return ''
  const dlssAvailable = !getFieldDimState('dlssInt8').disabled
  const fg = settingValue('frame_generation')
  const fgActive = fg !== 'default' && fg !== 'off'
  const wantsXess = settingValue('upscaler') === 'xess' || (fgActive && settingValue('frame_generator') === 'xess')
  const features = [
    { enabled: wantsXess, id: 'xess', label: 'Intel XeSS 3.0.2' },
    { enabled: config.launch.anrFrameGeneration !== 'off', id: 'anr-fg', label: 'Apex ANR Frame Generation (Beta)' },
    { enabled: dlssAvailable && settingValue('ray_reconstruction') === 'on', id: 'dlss-rr', label: 'DLSS Ray Reconstruction' },
    { enabled: dlssAvailable && config.launch.dlssInt8 !== 'off', id: 'dlss-int8', label: 'DLSS INT8 Accelerator' },
  ]
  const unavailable = !config.paths.larpExe
  const disabled = unavailable || runtimeBusy || isBusyProcess() || updateInstalling
  return features
    .filter(({ enabled, id }) => enabled && packages.some(pkg => pkg.id === id && pkg.status === 'Missing'))
    .map(({ id, label }) => `
      <div class="callout" role="note">
        <div class="callout-body">
          <span class="callout-icon">${icons.info}</span>
          <p class="callout-text">Install the <strong>${esc(label)}</strong> runtime to use this setting.</p>
        </div>
        <div class="callout-actions">
          <button type="button" class="btn sm primary" data-runtime="${esc(id)}" data-unavailable="${unavailable}"${disabled ? ' disabled' : ''}>
            ${icons.download}<span>Install ${esc(label)}</span>
          </button>
        </div>
      </div>`)
    .join('')
}

function formatKeyLabel(token: string): string {
  const map: Record<string, string> = {
    Mouse1: 'LMB',
    Mouse2: 'RMB',
    Mouse3: 'MMB',
    Mouse4: 'MB4',
    Mouse5: 'MB5',
    WheelUp: 'Wheel ↑',
    WheelDown: 'Wheel ↓',
    CapsLock: 'Caps',
    Backspace: 'Bksp',
    Left: '←',
    Up: '↑',
    Right: '→',
    Down: '↓',
  }
  if (map[token]) return map[token]
  if (/^0x[0-9a-f]{2}$/i.test(token)) {
    const code = Number.parseInt(token.slice(2), 16)
    if (code >= 0x70 && code <= 0x7b) return `F${code - 0x6f}`
    if (code >= 0x60 && code <= 0x69) return `Num${code - 0x60}`
    const vkNames: Record<number, string> = {
      0x14: 'Caps',
      0x21: 'PgUp',
      0x22: 'PgDn',
      0x23: 'End',
      0x24: 'Home',
      0x2d: 'Ins',
      0x2e: 'Del',
      0xa0: 'LShift',
      0xa1: 'RShift',
      0xa2: 'LCtrl',
      0xa3: 'RCtrl',
      0xa4: 'LAlt',
      0xa5: 'RAlt',
      0xba: ';',
      0xbb: '=',
      0xbc: ',',
      0xbd: '-',
      0xbe: '.',
      0xbf: '/',
      0xc0: '`',
      0xdb: '[',
      0xdc: '\\',
      0xdd: ']',
      0xde: "'",
    }
    if (vkNames[code]) return vkNames[code]
  }
  return token
}

function domKeyToToken(event: KeyboardEvent): string | null {
  const { code, key } = event
  if (/^Key([A-Z])$/.test(code)) return code.slice(3)
  if (/^Digit([0-9])$/.test(code)) return code.slice(5)
  if (key.length === 1 && /^[a-z0-9]$/i.test(key)) return key.toUpperCase()
  const named: Record<string, string> = {
    Backspace: 'Backspace',
    Tab: 'Tab',
    Enter: 'Enter',
    NumpadEnter: 'Enter',
    ShiftLeft: 'Shift',
    ShiftRight: 'Shift',
    ControlLeft: 'Ctrl',
    ControlRight: 'Ctrl',
    AltLeft: 'Alt',
    AltRight: 'Alt',
    CapsLock: 'CapsLock',
    Space: 'Space',
    ArrowLeft: 'Left',
    ArrowUp: 'Up',
    ArrowRight: 'Right',
    ArrowDown: 'Down',
  }
  if (named[code]) return named[code]
  if (/^F([1-9]|1[0-2])$/.test(code)) {
    return code
  }
  if (/^Numpad([0-9])$/.test(code)) {
    return 'Num' + code.slice(6)
  }
  const extraVk: Record<string, number> = {
    CapsLock: 0x14,
    PageUp: 0x21,
    PageDown: 0x22,
    End: 0x23,
    Home: 0x24,
    Insert: 0x2d,
    Delete: 0x2e,
    Semicolon: 0xba,
    Equal: 0xbb,
    Comma: 0xbc,
    Minus: 0xbd,
    Period: 0xbe,
    Slash: 0xbf,
    Backquote: 0xc0,
    BracketLeft: 0xdb,
    Backslash: 0xdc,
    BracketRight: 0xdd,
    Quote: 0xde,
  }
  if (extraVk[code] != null) {
    return '0x' + extraVk[code].toString(16).toUpperCase().padStart(2, '0')
  }
  return null
}

function mouseButtonToToken(button: number): string | null {
  switch (button) {
    case 0:
      return 'Mouse1'
    case 2:
      return 'Mouse2'
    case 1:
      return 'Mouse3'
    case 3:
      return 'Mouse4'
    case 4:
      return 'Mouse5'
    default:
      return null
  }
}

async function refreshBindings(notify = false): Promise<void> {
  bindingsLoading = true
  bindingsError = undefined
  try {
    const payload = await invoke<BindingsPayload>('load_bindings', {
      bindingsPath: config.paths.bindings,
      gameDir: config.paths.gameDir,
    })
    bindingsState = payload.bindings
    bindingsPath = payload.path
    bindingsExists = payload.exists
    if (notify) setNotice('Reloaded bindings.ini from disk.')
  } catch (error) {
    bindingsError = error instanceof Error ? error.message : String(error)
    if (notify) setNotice(error, true)
  } finally {
    bindingsLoading = false
    if (tab === 'Controls' && controlsTab === 'keybinds') drawControlsTabContent()
  }
}

async function persistBindings(label = 'Saved'): Promise<void> {
  if (!bindingsState) return
  savingCount++
  updateSyncPill()
  try {
    const payload = await invoke<BindingsPayload>('save_bindings', {
      bindingsPath: config.paths.bindings,
      gameDir: config.paths.gameDir,
      bindings: bindingsState,
    })
    bindingsState = payload.bindings
    bindingsPath = payload.path
    bindingsExists = payload.exists
    bindingsError = undefined
    if (!config.paths.bindings && payload.path) {
      config.paths.bindings = payload.path
      await invoke<void>('save_config', { config })
    }
    flashSaved(label)
  } catch (error) {
    setNotice(error, true)
  } finally {
    savingCount = Math.max(0, savingCount - 1)
    updateSyncPill()
  }
}

function scheduleBindingsSave(label = 'Saved', delay = 180): void {
  window.clearTimeout(bindingsSaveTimer)
  bindingsSaveTimer = window.setTimeout(() => {
    void persistBindings(label)
  }, delay)
}

function commitCapturedKey(token: string): void {
  if (!capturingBind || !bindingsState) return
  const { action, index } = capturingBind
  capturingBind = null
  const current = [...(bindingsState.keys[action] ?? [])]
  const existingIdx = current.findIndex(k => k.toLowerCase() === token.toLowerCase())
  if (index === null) {
    if (existingIdx === -1) current.push(token)
  } else {
    if (existingIdx !== -1 && existingIdx !== index) {
      current.splice(existingIdx, 1)
    }
    const targetIdx = Math.min(index, current.length)
    if (targetIdx < current.length) current[targetIdx] = token
    else current.push(token)
  }
  bindingsState.keys[action] = current
  if (tab === 'Controls' && controlsTab === 'keybinds') drawControlsTabContent()
  void persistBindings('Keybind saved')
}

function renderInterfaceSection(): string {
  const langSelectHtml = '<select id="launcher-language" class="select-native" data-launcher-language="1">' + LAUNCHER_LANGUAGES.map(([code, label]) => '<option value="' + esc(code) + '"' + ((config.language ?? 'en') === code ? ' selected' : '') + '>' + esc(label) + '</option>').join('') + '</select>'
  return `
    <div class="adv-section">
      <h3 class="adv-section-title">Interface</h3>
      <div class="flat-rows">
        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row">
              ${renderInfoTrigger('launcherLanguage', t('Launcher Language'), t('Changes the language of the Allan launcher interface.'))}
              <label class="setting-label" for="launcher-language">${esc(t('Launcher Language'))}</label>
            </div>
          </div>
          <div class="setting-control-cell wide">${langSelectHtml}</div>
        </div>
        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row">
              ${renderInfoTrigger('uiScale', t('Interface size'), t('Auto keeps crisp 100% native text and button sizes when resizing or maximizing, reordering layouts horizontally instead of zooming.'))}
              <span class="setting-label">${esc(t('Interface size'))}</span>
            </div>
          </div>
          <div class="setting-control-cell">${renderUiScaleControl()}</div>
        </div>
      </div>
    </div>`
}

function renderKeybindsTab(): string {
  if (bindingsLoading && !bindingsState) {
    return `<div class="empty-state">Loading bindings.ini…</div>`
  }
  if (!bindingsState) {
    return `<div class="empty-state">${esc(bindingsError || 'Could not load bindings.ini.')}
      <div style="margin-top:10px"><button type="button" class="btn sm" data-action="reload-bindings">${icons.refresh}<span>Retry</span></button></div>
    </div>`
  }
  const b = bindingsState
  const aimSliderPct = Math.max(0, Math.min(100, ((b.aimSensitivity - 0.0001) / (0.01 - 0.0001)) * 100))
  const stickSliderPct = Math.max(0, Math.min(100, ((b.sensitivity - 0.01) / (0.5 - 0.01)) * 100))

  const groupsHtml = keybindGroups
    .map(group => {
      const rowsHtml = group.actions
        .map(action => {
          const bound = b.keys[action.key] ?? []
          const isCapturingHere = capturingBind?.action === action.key
          const pillsHtml = bound
            .map((token, idx) => {
              if (isCapturingHere && capturingBind?.index === idx) {
                return `<span class="kb-capture-box">
                  <span class="kb-capture-prompt">Press key / mouse…</span>
                  <button type="button" class="btn sm ghost" data-kb-bind-esc="1" title="Bind Escape key">Esc</button>
                  <button type="button" class="btn sm ghost" data-kb-cancel="1">Cancel</button>
                </span>`
              }
              return `<span class="kb-pill">
                <button type="button" class="kb-pill-key" data-kb-capture="${esc(action.key)}" data-kb-index="${idx}" title="Click to rebind (${esc(token)})">${esc(formatKeyLabel(token))}</button>
                <button type="button" class="kb-pill-remove" data-kb-remove="${esc(action.key)}" data-kb-index="${idx}" aria-label="Remove ${esc(token)} from ${esc(action.label)}">${icons.close}</button>
              </span>`
            })
            .join('')

          const addCaptureHtml =
            isCapturingHere && capturingBind?.index === null
              ? `<span class="kb-capture-box">
                  <span class="kb-capture-prompt">Press key / mouse…</span>
                  <button type="button" class="btn sm ghost" data-kb-bind-esc="1" title="Bind Escape key">Esc</button>
                  <button type="button" class="btn sm ghost" data-kb-cancel="1">Cancel</button>
                </span>`
              : `<button type="button" class="kb-add-btn" data-kb-capture="${esc(action.key)}">${bound.length ? '+ Add' : '+ Bind'}</button>`

          return `
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-label-row">
                  ${renderInfoTrigger('kb_' + action.key, action.label, action.description)}
                  <span class="setting-label">${esc(action.label)}</span>
                  <span class="kb-pad-tag">${esc(action.pad)}</span>
                </div>
              </div>
              <div class="setting-control-cell">
                <div class="kb-pills">${pillsHtml}${addCaptureHtml}</div>
              </div>
            </div>`
        })
        .join('')

      if (group.collapsible) {
        return `
          <details class="card adv-disclosure" id="kb-look-disclosure"${lookKeysOpen ? ' open' : ''}>
            <summary>
              <span class="card-head-left">
                <span class="card-title">${esc(group.title)}</span>
                <span class="card-subtitle">Hold Alt + mouse or use I/J/K/L for 360° minigames (hotwiring, lockpicking, fishing)</span>
              </span>
              <span class="chevron">${icons.chevron}</span>
            </summary>
            <div class="flat-rows inset">${rowsHtml}</div>
          </details>`
      }

      return `
        <div class="adv-section">
          <h3 class="adv-section-title">${esc(group.title)}</h3>
          <div class="flat-rows">${rowsHtml}</div>
        </div>`
    })
    .join('')

  return `
    <div class="kb-toolbar">
      <div class="kb-toolbar-meta">
        <span class="kb-toolbar-path" title="${esc(bindingsPath)}">${esc(bindingsPath || 'bindings.ini')}${bindingsExists ? '' : ' (will be created on edit)'}</span>
        <span class="kb-toolbar-hint">Click any binding to rebind with keyboard, mouse buttons (LMB–MB5), or scroll wheel. Esc cancels capture.</span>
      </div>
      <button type="button" class="btn sm ghost" data-action="reload-bindings" title="Reload bindings.ini from disk">
        ${icons.refresh}<span>Reload</span>
      </button>
    </div>

    <div class="callout">
      <div class="callout-body">
        <span class="callout-icon">${icons.info}</span>
        <span class="callout-text"><strong>In-game preset: Classic.</strong> Make sure GTA VI's in-game controller scheme (<strong>Pause → Settings → Controls</strong>) is set to <strong>Classic</strong> so <strong>Shift</strong> sprints, <strong>Ctrl</strong> crouches, <strong>Space</strong> jumps, and PC key prompts match your bindings.</span>
      </div>
    </div>

    <div class="adv-section">
      <h3 class="adv-section-title">DualSense Controller</h3>
      <div class="flat-rows">${dualsenseFields.map(k => renderFieldByKey(k)).join('')}</div>
    </div>

    <div class="adv-section">
      <h3 class="adv-section-title">Mouse, Aim &amp; Sprint</h3>
      <div class="flat-rows">
        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row">
              ${renderInfoTrigger('kb_nativeAim', 'Native 1:1 Mouse Aim', 'Hooks the game camera for raw 1:1 mouse input without stick acceleration.')}
              <span class="setting-label">Native 1:1 Mouse Aim</span>
            </div>
          </div>
          <div class="setting-control-cell">
            <label class="switch">
              <input type="checkbox" data-kb-bool="nativeAim"${b.nativeAim ? ' checked' : ''}>
              <span class="switch-track"></span>
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row">
              ${renderInfoTrigger('kb_aimSensitivity', '1:1 Aim Sensitivity', 'Radians per mouse count when Native 1:1 Aim is enabled (default 0.0015).')}
              <span class="setting-label">1:1 Aim Sensitivity</span>
            </div>
          </div>
          <div class="setting-control-cell">
            <div class="kb-sens-control">
              <input type="range" class="range" data-kb-range="aimSensitivity" min="0.0001" max="0.01" step="0.0001"
                value="${Math.min(0.01, Math.max(0.0001, b.aimSensitivity))}" style="--fill:${aimSliderPct}%">
              <input type="number" class="input num" data-kb-num="aimSensitivity" min="0.00005" max="0.05" step="0.0001"
                value="${b.aimSensitivity}">
            </div>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row">
              ${renderInfoTrigger('kb_sensitivity', 'Stick Look Sensitivity', 'Fallback right-stick deflection per pixel when Native Aim is off or in weapon wheel (default 0.135).')}
              <span class="setting-label">Stick Look Sensitivity</span>
            </div>
          </div>
          <div class="setting-control-cell">
            <div class="kb-sens-control">
              <input type="range" class="range" data-kb-range="sensitivity" min="0.01" max="0.5" step="0.005"
                value="${Math.min(0.5, Math.max(0.01, b.sensitivity))}" style="--fill:${stickSliderPct}%">
              <input type="number" class="input num" data-kb-num="sensitivity" min="0.005" max="5" step="0.005"
                value="${b.sensitivity}">
            </div>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row">
              ${renderInfoTrigger('kb_invertY', 'Invert Y-Axis', 'Swaps vertical up and down look direction for 1:1 mouse aim.')}
              <span class="setting-label">Invert Y-Axis</span>
            </div>
          </div>
          <div class="setting-control-cell">
            <label class="switch">
              <input type="checkbox" data-kb-bool="invertY"${b.invertY ? ' checked' : ''}>
              <span class="switch-track"></span>
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row">
              ${renderInfoTrigger('kb_menuMouse', 'Menu & Map Mouse Cursor', 'Enables hover selection, left/right click, wheel scroll, and map dragging with the mouse.')}
              <span class="setting-label">Menu &amp; Map Mouse Cursor</span>
            </div>
          </div>
          <div class="setting-control-cell">
            <label class="switch">
              <input type="checkbox" data-kb-bool="menuMouse"${b.menuMouse ? ' checked' : ''}>
              <span class="switch-track"></span>
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row">
              ${renderInfoTrigger('kb_prompts', 'On-Screen Button Prompts', 'Shows PC keyboard key caps matching your bindings.ini, PlayStation symbols, or Xbox icons (applies on next launch).')}
              <span class="setting-label">On-Screen Button Prompts</span>
            </div>
          </div>
          <div class="setting-control-cell">
            <div class="segmented" role="radiogroup" aria-label="Button Prompts">${promptStyleOptions
              .map(
                opt =>
                  `<button type="button" class="seg-btn" data-kb-prompts="${esc(opt.value)}" aria-pressed="${b.prompts === opt.value}">${esc(opt.label)}</button>`,
              )
              .join('')}</div>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row">
              ${renderInfoTrigger('kb_nativeActions', 'Native PC Actions', "Hooks GTA VI's native control system for H headlights, G quick-throw, X shoulder swap, Ctrl dive, RMB drive-by aim, and 0 ms minigame detection.")}
              <span class="setting-label">Native PC Actions</span>
            </div>
          </div>
          <div class="setting-control-cell">
            <label class="switch">
              <input type="checkbox" data-kb-bool="nativeActions"${b.nativeActions ? ' checked' : ''}>
              <span class="switch-track"></span>
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row">
              ${renderInfoTrigger('kb_wheelWeaponSwitch', 'Scroll-Wheel Weapon Switch', 'Scroll wheel cycles weapons on foot and items inside the Weapon Wheel (Map zoom and Menus unaffected).')}
              <span class="setting-label">Scroll-Wheel Weapon Switch</span>
            </div>
          </div>
          <div class="setting-control-cell">
            <label class="switch">
              <input type="checkbox" data-kb-bool="wheelWeaponSwitch"${b.wheelWeaponSwitch ? ' checked' : ''}>
              <span class="switch-track"></span>
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row">
              ${renderInfoTrigger('kb_keyboardDriving', 'Per-Seat Keyboard Driving & Aircraft', 'W/S gas & brake, Space handbrake (cars) / boat jump (boats) / Auto Drive (Cinematic), Q/E aircraft yaw. F5 toggles off live.')}
              <span class="setting-label">Per-Seat Keyboard Driving &amp; Aircraft</span>
            </div>
          </div>
          <div class="setting-control-cell">
            <label class="switch">
              <input type="checkbox" data-kb-bool="keyboardDriving"${b.keyboardDriving ? ' checked' : ''}>
              <span class="switch-track"></span>
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row">
              ${renderInfoTrigger('kb_vehicleAutoCenter', 'Vehicle Camera Auto-Center', 'Auto holds the camera free for 1.5s after mouse motion (GTA V PC feel). F8 cycles live in-game.')}
              <span class="setting-label">Vehicle Camera Auto-Center</span>
            </div>
          </div>
          <div class="setting-control-cell">
            <div class="segmented" role="radiogroup" aria-label="Vehicle Camera Auto-Center">${autoCenterOptions
              .map(
                opt =>
                  `<button type="button" class="seg-btn" data-kb-autocenter="${esc(opt.value)}" aria-pressed="${b.vehicleAutoCenter === opt.value}">${esc(opt.label)}</button>`,
              )
              .join('')}</div>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row">
              ${renderInfoTrigger('kb_sprintMode', 'Sprint Mode', 'Only used if you bind an extra Auto-Sprint key (Shift already sprints on Classic via A).')}
              <span class="setting-label">Sprint Mode</span>
            </div>
          </div>
          <div class="setting-control-cell">
            <div class="segmented" role="radiogroup" aria-label="Sprint Mode">${sprintModeOptions
              .map(
                opt =>
                  `<button type="button" class="seg-btn" data-kb-sprint="${esc(opt.value)}" aria-pressed="${b.sprintMode === opt.value}">${esc(opt.label)}</button>`,
              )
              .join('')}</div>
          </div>
        </div>
      </div>
    </div>

    ${groupsHtml}`
}

function isSectionAnyActive(keys: string[]): boolean {
  return keys.some(key => {
    if (key in config.launch) {
      const k = key as keyof LaunchOptions
      const v = config.launch[k]
      if (typeof v === 'boolean') return v
      if (typeof v === 'string') return v !== 'off' && v !== 'default'
      return false
    }
    const tv = settingValue(key)
    return tv !== 'default' && tv !== 'off'
  })
}

function countModifiedInKeys(keys: string[]): number {
  let n = 0
  for (const key of keys) {
    if (key === 'resolution' || key in config.launch) {
      if (isLaunchModified(key as keyof LaunchOptions)) n++
    } else if (definitions.has(key)) {
      if (isTitleModified(key)) n++
    }
  }
  return n
}

function countTabModifications(tabId: SettingsTab): number {
  if (tabId === 'graphics') return countModifiedInKeys([...graphicsTabFields, ...postfxFields])
  if (tabId === 'upscaling') return countModifiedInKeys(upscalingTabFields)
  if (tabId === 'external_fg') return config.launch.igpuOffload !== boot.defaultLaunch.igpuOffload ? 1 : 0
  if (tabId === 'advanced') {
    const advKeys = [...advancedEngineFields, ...advancedOverrideFields, ...[...definitions.values()].filter(d => d.advanced).map(d => d.key)]
    return countModifiedInKeys(advKeys)
  }
  return 0
}

function renderSettingSectionCard(section: SettingSectionGroup, rowsHtml: string, forceOpen = false): string {
  if (!rowsHtml.trim()) return ''
  const modCount = countModifiedInKeys(section.keys)
  const badges = [
    section.experimental ? '<span class="setting-badge is-exp">Experimental</span>' : '',
    modCount > 0 ? `<span class="setting-badge is-mod">${modCount} modified</span>` : '',
  ]
    .filter(Boolean)
    .join('')

  if (section.collapsible) {
    const open = forceOpen || isSectionAnyActive(section.keys)
    return `
      <details class="ui-card ui-card-collapsible" id="section-${esc(section.id)}"${open ? ' open' : ''}>
        <summary class="ui-card-head">
          <div class="ui-card-copy">
            <div class="ui-card-title-row">
              <h3 class="ui-card-title">${esc(section.title)}</h3>
              ${badges}
            </div>
            <p class="ui-card-sub">${esc(section.subtitle)}</p>
          </div>
          <span class="chevron">${icons.chevron}</span>
        </summary>
        <div class="flat-rows">${rowsHtml}</div>
      </details>`
  }

  return `
    <section class="ui-card" id="section-${esc(section.id)}">
      <div class="ui-card-head">
        <div class="ui-card-copy">
          <div class="ui-card-title-row">
            <h3 class="ui-card-title">${esc(section.title)}</h3>
            ${badges}
          </div>
          <p class="ui-card-sub">${esc(section.subtitle)}</p>
        </div>
      </div>
      <div class="flat-rows">${rowsHtml}</div>
    </section>`
}

function drawSettingsTabContent(): void {
  const host = el('settings-content')
  if (!host) return

  // Update underline tabs active state & modified counts
  for (const btn of document.querySelectorAll<HTMLButtonElement>('[data-settings-tab]')) {
    const id = btn.dataset.settingsTab as SettingsTab
    const active = id === settingsTab
    btn.setAttribute('aria-selected', String(active))
    const badge = btn.querySelector<HTMLElement>('.tab-mod-count')
    if (badge) {
      const count = countTabModifications(id)
      badge.textContent = count > 0 ? String(count) : ''
      badge.hidden = count === 0
    }
  }

  const clearBtn = el<HTMLButtonElement>('search-clear')
  if (clearBtn) clearBtn.hidden = !search.trim()

  // Update Reset Tab button label/visibility
  const resetBtn = el<HTMLButtonElement>('reset-tab-btn')
  if (resetBtn) {
    resetBtn.hidden = settingsTab === 'external_fg' || search.trim().length > 0
  }

  const words = search.toLowerCase().trim().split(/\s+/).filter(Boolean)
  const matches = (...parts: string[]): boolean => {
    if (!words.length) return true
    const hay = parts.join(' ').toLowerCase()
    return words.every(w => hay.includes(w))
  }

  const filterKeys = (keys: string[], groupLabel: string, tagAdvanced = false): { html: string; count: number } => {
    let count = 0
    const html = keys
      .map(key => {
        const advChip = tagAdvanced && uiMode === 'simple' && isAdvancedOnlyKey(key)
        const def = definitions.get(key)
        if (def && matches(groupLabel, key, def.label, friendlyDescriptions[key] ?? def.description, ...def.choices)) {
          const rendered = renderTitleSettingRow(def, advChip)
          if (rendered) count++
          return rendered
        }
        const lf = launchFields.find(f => f.key === key)
        if (lf && matches(groupLabel, key, lf.label, lf.description, ...(lf.choices?.map(c => c[1]) ?? []))) {
          const rendered = renderLaunchFieldRow(lf, advChip)
          if (rendered) count++
          return rendered
        }
        return ''
      })
      .join('')
    return { html, count }
  }

  // Global live search across ALL settings tabs when query is active (Simple + Advanced both searchable)
  if (words.length > 0) {
    let totalMatches = 0
    const cards: string[] = []
    const allGroups: { section: SettingSectionGroup; tag: string }[] = [
      ...graphicsSections.map(section => ({ section, tag: `graphics ${section.title}` })),
      ...upscalingSections.map(section => ({ section, tag: `upscaling dlss fsr frame gen ${section.title}` })),
      {
        section: {
          id: 'search-game',
          title: 'Game & Launch',
          subtitle: 'Startup and core launcher preferences.',
          keys: gameTabLaunchFields,
        },
        tag: 'game launch intro',
      },
      {
        section: {
          id: 'search-engine',
          title: 'Engine & Performance Tuning',
          subtitle: 'Advanced thread, memory, and engine parameters.',
          keys: advancedEngineFields,
        },
        tag: 'advanced engine performance tuning',
      },
      {
        section: {
          id: 'search-overrides',
          title: 'Overrides & Entitlements',
          subtitle: 'Custom DLL overrides and DLC entitlements.',
          keys: advancedOverrideFields,
        },
        tag: 'advanced overrides entitlements mfg unlocker',
      },
    ]

    for (const { section, tag } of allGroups) {
      const res = filterKeys(section.keys, tag, true)
      if (res.count > 0) {
        totalMatches += res.count
        cards.push(renderSettingSectionCard({ ...section, collapsible: false }, res.html, true))
      }
    }

    const matchedPaths = [...gameTabPathKeys, 'shaderReplace' as keyof Paths].filter(pk => {
      const pf = pathFields.find(f => f.key === pk)
      return pf && matches('paths folders directory', pk, pf.label, pf.help)
    })
    if (matchedPaths.length > 0) {
      totalMatches += matchedPaths.length
      cards.push(
        renderSettingSectionCard(
          { id: 'search-paths', title: 'Paths & Folders', subtitle: 'Game, cache, data, and shader paths.', keys: [] },
          matchedPaths.map(renderPathSettingRow).join(''),
        ),
      )
    }

    const advancedDefs = [...definitions.values()].filter(def => def.advanced)
    let untestedCount = 0
    const untestedHtml = advancedGroups
      .map(group => {
        const defs = advancedDefs.filter(
          def =>
            advancedGroup(def) === group &&
            matches('untested engine graphics', group, def.key, def.label, def.description, ...def.choices),
        )
        if (!defs.length) return ''
        untestedCount += defs.length
        return `<div class="adv-group-title">${esc(group)} · ${defs.length}</div>
          <div class="flat-rows inset">${defs.map(d => renderTitleSettingRow(d, uiMode === 'simple')).join('')}</div>`
      })
      .join('')
    if (untestedCount > 0) {
      totalMatches += untestedCount
      cards.push(`
        <section class="ui-card">
          <div class="ui-card-head">
            <div class="ui-card-copy">
              <div class="ui-card-title-row">
                <h3 class="ui-card-title">Untested Title Graphics</h3>
                <span class="setting-badge is-exp">${untestedCount} matches</span>
              </div>
              <p class="ui-card-sub">Raw engine settings matching your query.</p>
            </div>
          </div>
          ${untestedHtml}
        </section>`)
    }

    host.innerHTML =
      totalMatches > 0
        ? `<div class="search-summary">Showing <strong>${totalMatches}</strong> matching setting${totalMatches === 1 ? '' : 's'} across all categories (including Advanced)</div>
           <div class="cards-stack">${cards.join('')}</div>`
        : `<div class="empty-state">No settings match “${esc(search.trim())}”.</div>`
    return
  }

  const simpleBanner =
    uiMode === 'simple'
      ? `<div class="simple-mode-banner">
          <span>Showing essential controls. Switch to <strong>Advanced</strong> in the top bar for GPU Lab, RT Boosters, VRAM Offload &amp; Engine Overrides.</span>
          <button type="button" class="btn sm" data-ui-mode="advanced">Switch to Advanced</button>
        </div>`
      : ''

  if (settingsTab === 'graphics') {
    const cardsHtml = graphicsSections
      .filter(sec => uiMode === 'advanced' || !ADVANCED_SECTION_IDS.has(sec.id))
      .map(sec => {
        const keys = uiMode === 'simple' ? sec.keys.filter(k => SIMPLE_GRAPHICS_KEYS.has(k)) : sec.keys
        if (!keys.length) return ''
        return renderSettingSectionCard({ ...sec, keys }, keys.map(k => renderFieldByKey(k)).join(''))
      })
      .filter(Boolean)
      .join('')
    host.innerHTML = `<div class="cards-stack">${cardsHtml}${simpleBanner}</div>`
    return
  }

  if (settingsTab === 'upscaling') {
    const cardsHtml = upscalingSections
      .filter(sec => uiMode === 'advanced' || !ADVANCED_SECTION_IDS.has(sec.id))
      .map(sec => {
        const keys = uiMode === 'simple' ? sec.keys.filter(k => SIMPLE_UPSCALING_KEYS.has(k)) : sec.keys
        if (!keys.length) return ''
        return renderSettingSectionCard({ ...sec, keys }, keys.map(k => renderFieldByKey(k)).join(''))
      })
      .filter(Boolean)
      .join('')
    host.innerHTML = `
      ${renderUpscalingCallout()}
      ${renderDlssRuntimeCallouts()}
      <div class="cards-stack">${cardsHtml}${simpleBanner}</div>`
    return
  }

  if (settingsTab === 'external_fg') {
    host.innerHTML = renderExternalFg()
    return
  }

  // Advanced tab: Engine Tuning + Overrides + Untested engine fields
  const engineHtml = advancedEngineFields.map(k => renderFieldByKey(k)).join('')
  const overridesHtml = advancedOverrideFields.map(k => renderFieldByKey(k)).join('') + renderPathSettingRow('shaderReplace')

  const advancedDefs = [...definitions.values()].filter(def => def.advanced)
  let untestedCount = 0
  const untestedGroupsHtml = advancedGroups
    .map(group => {
      const defs = advancedDefs.filter(def => advancedGroup(def) === group)
      if (!defs.length) return ''
      untestedCount += defs.length
      return `<div class="adv-group-title">${esc(group)} · ${defs.length}</div>
        <div class="flat-rows inset">${defs.map(d => renderTitleSettingRow(d)).join('')}</div>`
    })
    .join('')

  host.innerHTML = `
    <div class="cards-stack">
      ${renderSettingSectionCard(
        {
          id: 'adv-engine',
          title: 'Engine & Performance Tuning',
          subtitle: 'Subrender worker threads, streaming & VRAM budgets, and DirectStorage cache.',
          keys: advancedEngineFields,
        },
        engineHtml,
      )}
      ${renderSettingSectionCard(
        {
          id: 'adv-overrides',
          title: 'Overrides & Entitlements',
          subtitle: 'Custom DLL paths, shader replacements folder, and DLC packs.',
          keys: advancedOverrideFields,
        },
        overridesHtml,
      )}
      ${
        untestedGroupsHtml
          ? `<details class="ui-card ui-card-collapsible" id="advanced-disclosure"${untestedOpen ? ' open' : ''}>
              <summary class="ui-card-head">
                <div class="ui-card-copy">
                  <div class="ui-card-title-row">
                    <h3 class="ui-card-title">Untested Title Graphics</h3>
                    <span class="setting-badge is-exp">${untestedCount} raw engine keys</span>
                  </div>
                  <p class="ui-card-sub">Direct engine toggles exposed from settings.ini · host effect untested.</p>
                </div>
                <span class="chevron">${icons.chevron}</span>
              </summary>
              ${untestedGroupsHtml}
            </details>`
          : ''
      }
    </div>`
}

function renderSettings(): string {
  const visibleTabs = settingsTabs.filter(item => uiMode === 'advanced' || !item.advancedOnly)
  if (!visibleTabs.some(item => item.id === settingsTab)) {
    settingsTab = 'graphics'
  }
  return `
    <div class="settings-shell">
      <div class="tabs-row">
        <div class="underline-tabs" role="tablist" aria-label="Graphics categories">
          ${visibleTabs
            .map(item => {
              const count = countTabModifications(item.id)
              return `<button type="button" class="underline-tab" role="tab" data-settings-tab="${item.id}" aria-selected="${settingsTab === item.id}">
                <span>${esc(item.label)}</span>
                <span class="tab-mod-count"${count > 0 ? '' : ' hidden'}>${count > 0 ? count : ''}</span>
              </button>`
            })
            .join('')}
        </div>
        <div class="settings-header-right">
          <span class="sync-pill" id="settings-sync-pill"><span class="dot ok"></span><span>${esc(t('Auto-saved'))}</span></span>
          <button type="button" class="link-btn quiet" id="reset-tab-btn" data-action="reset-tab">
            ${icons.revert}<span>${esc(t('Reset tab'))}</span>
          </button>
        </div>
      </div>
      <div class="settings-toolbar">
        <div class="search-wrap">
          <span class="search-icon">${icons.search}</span>
          <input type="text" class="input" id="setting-search" value="${esc(search)}"
            placeholder="Search all settings… (Ctrl+K)" autocomplete="off" spellcheck="false" aria-label="Search all settings">
          <button type="button" class="search-clear" id="search-clear" data-action="clear-search" aria-label="Clear search"${search ? '' : ' hidden'}>${icons.close}</button>
        </div>
        <div class="impact-legend" title="Hardware impact indicator shown beside each setting — click ! for full tips">
          <span class="impact-pill is-pos">+GPU/CPU/RAM</span>
          <span class="impact-legend-label">Lighter</span>
          <span class="impact-pill is-neg">−GPU/CPU/RAM</span>
          <span class="impact-legend-label">Heavier</span>
        </div>
        <button type="button" class="btn sm ghost" data-action="reload-settings" title="Reload settings.ini from disk">
          ${icons.refresh}<span>Reload INI</span>
        </button>
      </div>
      <div class="settings-content" id="settings-content"></div>
    </div>`
}

function renderGameAndPaths(): string {
  return `
    <div class="cards-stack">
      <section class="ui-card">
        <div class="ui-card-head">
          <div class="ui-card-copy">
            <h3 class="ui-card-title">Startup &amp; Interface</h3>
            <p class="ui-card-sub">Language, intro skip, weather patch, iGPU UI offload, and launcher scale.</p>
          </div>
        </div>
        <div class="flat-rows">
          ${gameTabLaunchFields.map(k => renderFieldByKey(k)).join('')}
        </div>
        ${renderInterfaceSection()}
      </section>
      <section class="ui-card">
        <div class="ui-card-head">
          <div class="ui-card-copy">
            <h3 class="ui-card-title">Paths &amp; Driver Profile</h3>
            <p class="ui-card-sub">Game install, shader cache, bindings, and NVIDIA shader heap profile.</p>
          </div>
        </div>
        <div class="flat-rows">
          ${gameTabPathKeys.map(renderPathSettingRow).join('')}
          <div class="setting-row">
            <div class="setting-info">
              <div class="setting-label-row">
                ${renderInfoTrigger('nvProfile', 'NVIDIA Driver Shader Profile', 'Applies NVIDIA driver profile tweaks via allan.exe (sets 2 GB shader heap; may ask for admin rights).')}
                <span class="setting-label">NVIDIA Driver Shader Profile</span>
              </div>
            </div>
            <div class="setting-control-cell">
              <button type="button" class="btn sm" data-process="profile">${icons.spark}<span>Apply NV Profile</span></button>
            </div>
          </div>
        </div>
      </section>
    </div>`
}

function renderControls(): string {
  const activeMods = modsInfo?.mods.filter(m => m.enabled).length ?? 0
  return `
    <div class="settings-shell">
      <div class="tabs-row">
        <div class="underline-tabs" role="tablist" aria-label="Controls and Mods">
          <button type="button" class="underline-tab" role="tab" data-controls-tab="keybinds" aria-selected="${controlsTab === 'keybinds'}">
            <span>Keybinds &amp; DualSense</span>
          </button>
          <button type="button" class="underline-tab" role="tab" data-controls-tab="mods" aria-selected="${controlsTab === 'mods'}">
            <span>Mods</span>
            <span class="tab-mod-count" id="ctrl-badge-mods"${activeMods > 0 ? '' : ' hidden'}>${activeMods > 0 ? activeMods : ''}</span>
          </button>
        </div>
        <div class="settings-header-right">
          <span class="sync-pill" id="settings-sync-pill"><span class="dot ok"></span><span>${esc(t('Auto-saved'))}</span></span>
          <button type="button" class="link-btn quiet" id="reset-controls-btn" data-action="reset-keybinds"${controlsTab === 'keybinds' ? '' : ' hidden'}>
            ${icons.revert}<span>Reset keybinds</span>
          </button>
        </div>
      </div>
      <div class="settings-content" id="controls-content"></div>
    </div>`
}

function drawControlsTabContent(): void {
  const host = el('controls-content')
  if (!host) return
  for (const btn of document.querySelectorAll<HTMLButtonElement>('[data-controls-tab]')) {
    btn.setAttribute('aria-selected', String(btn.dataset.controlsTab === controlsTab))
  }
  const resetBtn = el<HTMLButtonElement>('reset-controls-btn')
  if (resetBtn) resetBtn.hidden = controlsTab !== 'keybinds'

  if (controlsTab === 'keybinds') {
    if (!bindingsState && !bindingsLoading && !bindingsError) {
      void refreshBindings()
    }
    host.innerHTML = renderKeybindsTab()
  } else {
    host.innerHTML = renderMods()
  }
  updateChrome()
}

function renderSystem(): string {
  const setupProblems = setupChecks.filter(c => c.status === 'bad' || c.status === 'warn').length
  const missingRuntimes =
    runtimesChecked && packages.length > 0 ? packages.filter(p => p.status !== 'Verified').length : 0
  return `
    <div class="settings-shell${systemTab === 'console' ? ' is-console-shell' : ''}">
      <div class="tabs-row">
        <div class="underline-tabs" role="tablist" aria-label="System tools">
          <button type="button" class="underline-tab" role="tab" data-system-tab="setup" aria-selected="${systemTab === 'setup'}">
            <span>PC Setup</span>
            <span class="tab-mod-count is-warn" id="sys-badge-setup"${setupProblems > 0 ? '' : ' hidden'}>${setupProblems > 0 ? setupProblems : ''}</span>
          </button>
          <button type="button" class="underline-tab" role="tab" data-system-tab="runtimes" aria-selected="${systemTab === 'runtimes'}">
            <span>Runtimes</span>
            <span class="tab-mod-count is-warn" id="sys-badge-runtimes"${missingRuntimes > 0 ? '' : ' hidden'}>${missingRuntimes > 0 ? missingRuntimes : ''}</span>
          </button>
          <button type="button" class="underline-tab" role="tab" data-system-tab="game" aria-selected="${systemTab === 'game'}">
            <span>Game &amp; Paths</span>
          </button>
          <button type="button" class="underline-tab" role="tab" data-system-tab="console" aria-selected="${systemTab === 'console'}">
            <span>Console &amp; Logs</span>
            <span class="dot live tab-live-dot" id="sys-dot-console"${process?.active ? '' : ' hidden'}></span>
          </button>
        </div>
        <div class="settings-header-right">
          <span class="sync-pill" id="settings-sync-pill"><span class="dot ok"></span><span>${esc(t('Auto-saved'))}</span></span>
        </div>
      </div>
      <div class="settings-content${systemTab === 'console' ? ' is-console-content' : ''}" id="system-content"></div>
    </div>`
}

function drawSystemTabContent(): void {
  const host = el('system-content')
  if (!host) return
  const canvas = el('canvas')
  if (canvas) canvas.classList.toggle('is-console', tab === 'System' && systemTab === 'console')
  const shell = host.closest('.settings-shell')
  if (shell) shell.classList.toggle('is-console-shell', systemTab === 'console')
  host.classList.toggle('is-console-content', systemTab === 'console')

  for (const btn of document.querySelectorAll<HTMLButtonElement>('[data-system-tab]')) {
    btn.setAttribute('aria-selected', String(btn.dataset.systemTab === systemTab))
  }

  if (systemTab === 'setup') {
    host.innerHTML = renderSetup()
  } else if (systemTab === 'runtimes') {
    host.innerHTML = renderRuntimes()
    drawRuntimeProgress()
  } else if (systemTab === 'game') {
    host.innerHTML = renderGameAndPaths()
  } else {
    host.innerHTML = renderConsole()
    appendConsoleLines(logLines, true)
    wireConsoleScroll()
  }
  updateChrome()
}

function renderFaq(): string {
  return `
    <div class="faq-shell">
      <div class="faq-toolbar">
        <div class="search-wrap faq-search-wrap">
          <span class="search-icon">${icons.search}</span>
          <input type="text" class="input" id="faq-search" value="${esc(faqSearch)}"
            placeholder="Search by GPU (GTX 1060, RTX 2060, 4090), error (0x887A0005), Bestia, stutter, saves…"
            autocomplete="off" spellcheck="false" aria-label="Search FAQ">
          <button type="button" class="search-clear" id="faq-search-clear" data-action="clear-faq-search" aria-label="Clear FAQ search"${faqSearch ? '' : ' hidden'}>${icons.close}</button>
        </div>
        <div class="faq-pills" id="faq-pills" role="tablist" aria-label="FAQ categories">
          ${FAQ_CATEGORIES.map(cat => {
            const count =
              cat.id === 'all' ? FAQ_ENTRIES.length : FAQ_ENTRIES.filter(e => e.category === cat.id).length
            return `<button type="button" class="filter-pill" data-faq-cat="${cat.id}" aria-pressed="${faqCategory === cat.id}">
              <span>${esc(cat.label)}</span><span class="filter-pill-count">${count}</span>
            </button>`
          }).join('')}
        </div>
      </div>
      <div class="faq-list" id="faq-list"></div>
    </div>`
}

function drawFaqList(): void {
  const host = el('faq-list')
  if (!host) return

  const clearBtn = el<HTMLButtonElement>('faq-search-clear')
  if (clearBtn) clearBtn.hidden = !faqSearch.trim()

  for (const btn of document.querySelectorAll<HTMLButtonElement>('[data-faq-cat]')) {
    btn.setAttribute('aria-pressed', String(btn.dataset.faqCat === faqCategory))
  }

  const words = faqSearch.toLowerCase().trim().split(/\s+/).filter(Boolean)
  const filtered = FAQ_ENTRIES.filter(entry => {
    if (faqCategory !== 'all' && entry.category !== faqCategory) return false
    if (!words.length) return true
    const hay = [
      entry.question,
      entry.summary,
      entry.badge ?? '',
      ...entry.tags,
      ...entry.paragraphs,
      ...(entry.bullets ?? []),
      entry.tip ?? '',
    ]
      .join(' ')
      .toLowerCase()
    return words.every(w => hay.includes(w))
  })

  if (!filtered.length) {
    host.innerHTML = `<div class="empty-state">No FAQ articles match “${esc(faqSearch.trim())}”. Try searching a GPU model (e.g. <strong>GTX 1060</strong>, <strong>RTX 2060</strong>, <strong>RTX 4090</strong>), <strong>Bestia</strong>, <strong>stutter</strong>, or <strong>crash</strong>.</div>`
    return
  }

  const autoOpenAll = words.length > 0 && filtered.length <= 4
  host.innerHTML = filtered
    .map(entry => {
      const isOpen = autoOpenAll || openFaqIds.has(entry.id)
      const bulletsHtml = entry.bullets?.length
        ? `<ul class="faq-bullets">${entry.bullets.map(b => `<li>${esc(b)}</li>`).join('')}</ul>`
        : ''
      const tipHtml = entry.tip
        ? `<div class="faq-tip"><strong>Pro tip:</strong> ${esc(entry.tip)}</div>`
        : ''
      const ctaHtml = entry.cta
        ? `<div class="faq-cta-row"><button type="button" class="btn sm primary" data-action="${esc(entry.cta.action)}">${icons.arrowRight}<span>${esc(entry.cta.label)}</span></button></div>`
        : ''
      return `
        <details class="ui-card faq-card" data-faq-id="${esc(entry.id)}"${isOpen ? ' open' : ''}>
          <summary class="faq-summary">
            <div class="faq-summary-copy">
              <div class="faq-summary-title-row">
                <h3 class="faq-question">${esc(entry.question)}</h3>
                ${entry.badge ? `<span class="faq-badge">${esc(entry.badge)}</span>` : ''}
              </div>
              <p class="faq-sub">${esc(entry.summary)}</p>
            </div>
            <span class="chevron">${icons.chevron}</span>
          </summary>
          <div class="faq-body">
            ${entry.paragraphs.map(p => `<p>${esc(p)}</p>`).join('')}
            ${bulletsHtml}
            ${tipHtml}
            ${ctaHtml}
          </div>
        </details>`
    })
    .join('')
}

function syncSliderInPlace(key: string): void {
  const current = settingValue(key)
  const slider = document.querySelector<HTMLInputElement>(`input[data-slider="${CSS.escape(key)}"]`)
  if (!slider) return
  const sl = formatSliderReadout(key, current)
  slider.value = String(sl.index)
  slider.style.setProperty('--fill', `${sl.pct}%`)
  slider.classList.toggle('is-default', sl.isDefault)
  const readout = el('slider-readout-' + key)
  if (readout) {
    readout.textContent = sl.text
    readout.classList.toggle('is-default', sl.isDefault)
  }
  const row = slider.closest<HTMLElement>('.setting-row')
  if (row) row.classList.toggle('is-modified', isTitleModified(key))
}

function refreshSettingsViewPreservingFocus(): void {
  if (tab === 'Play') {
    updateQuickGraphics()
    return
  }
  if (tab === 'System' && systemTab === 'game') {
    drawSystemTabContent()
    return
  }
  if (tab === 'Controls') {
    drawControlsTabContent()
    return
  }
  if (tab !== 'Settings') return
  const activeEl = document.activeElement
  const activeKey =
    activeEl instanceof HTMLElement
      ? activeEl.id || activeEl.dataset.segKey || activeEl.dataset.option || activeEl.dataset.setting
      : undefined
  const activeSegVal = activeEl instanceof HTMLElement ? activeEl.dataset.segValue : undefined
  drawSettingsTabContent()
  if (activeKey) {
    const nextFocus = activeSegVal
      ? document.querySelector<HTMLElement>(
          `button[data-seg-key="${CSS.escape(activeKey)}"][data-seg-value="${CSS.escape(activeSegVal)}"]`,
        )
      : el(activeKey)
    nextFocus?.focus({ preventScroll: true })
  }
}

/* ============================================================================
 * RUNTIMES VIEW
 * ============================================================================ */

function runtimeFolderFor(pkg: Package): string {
  const root = larpRootDir()
  if (!root) return ''
  return pkg.folder ? `${root}\\${pkg.folder}` : root
}

function renderRuntimeBadgeHtml(status: string): string {
  if (status === 'Verified') return `${icons.shieldCheck}<span>SHA-256 Verified</span>`
  if (status === 'Downloading') return `<span class="dot live"></span><span>Downloading</span>`
  if (status === 'Installed') return `<span class="dot warn"></span><span>Hash Mismatch</span>`
  return `<span class="dot hollow"></span><span>Missing</span>`
}

function renderRuntimes(): string {
  const root = larpRootDir()
  const missingCount = packages.filter(p => p.status === 'Missing').length
  const verifiedCount = packages.filter(p => p.status === 'Verified').length
  const canInstallAll = missingCount > 0 && !!config.paths.larpExe

  const listHtml = packages.length
    ? packages
        .map(pkg => {
          const isDownloading = runtimeBusy && runtimeProgress?.id === pkg.id
          const status = isDownloading ? 'Downloading' : pkg.status
          const installLabel = pkg.status === 'Installed' ? 'Repair' : 'Install'
          const highlight = runtimeHighlights[pkg.id]
          const folderDisp = pkg.folder ? `${pkg.folder}\\` : '.\\'
          const dotCls =
            status === 'Verified'
              ? 'ok'
              : status === 'Downloading'
                ? 'live'
                : status === 'Installed'
                  ? 'warn'
                  : 'hollow'
          const missingNote = pkg.missing.length ? `Missing: ${pkg.missing.join(', ')}` : ''
          const mismatchNote = pkg.mismatched.length ? `SHA-256 differs: ${pkg.mismatched.join(', ')}` : ''

          return `
            <article class="runtime-row">
              <div class="runtime-info">
                <div class="runtime-title-line">
                  <span class="dot ${dotCls}" id="rt-dot-${esc(pkg.id)}"></span>
                  <h2 class="runtime-title">${esc(pkg.title)}</h2>
                  ${highlight ? `<span class="runtime-tag">${esc(highlight)}</span>` : ''}
                  <span class="runtime-folder-tag">${esc(folderDisp)}</span>
                </div>
                <p class="runtime-detail">${esc(pkg.detail)}</p>
                ${missingNote ? `<p class="runtime-files-note">${esc(missingNote)}</p>` : ''}
                ${mismatchNote ? `<p class="runtime-files-note">${esc(mismatchNote)}</p>` : ''}
              </div>
              <div class="runtime-actions">
                <span class="verify-badge" id="badge-${esc(pkg.id)}" data-status="${esc(status)}">${renderRuntimeBadgeHtml(status)}</span>
                ${
                  pkg.status !== 'Verified'
                    ? `<button type="button" class="btn sm primary" data-runtime="${esc(pkg.id)}" data-unavailable="${!config.paths.larpExe}">${icons.download}<span>${installLabel}</span></button>`
                    : ''
                }
                <button type="button" class="btn sm" data-runtime="import" data-package="${esc(pkg.id)}" data-unavailable="${!config.paths.larpExe}" title="Import local verified files">
                  ${icons.upload}<span>Import</span>
                </button>
                <button type="button" class="btn sm ghost" data-open-runtime-folder="${esc(pkg.id)}" ${!root ? 'disabled' : ''} title="Open ${esc(runtimeFolderFor(pkg) || 'runtime folder')}">
                  ${icons.folder}<span>Folder</span>
                </button>
              </div>
              <div class="runtime-progress-slot" id="progress-${esc(pkg.id)}" hidden>
                <div class="runtime-progress-meta">
                  <span id="progress-label-${esc(pkg.id)}"></span>
                  <span id="progress-pct-${esc(pkg.id)}"></span>
                </div>
                <div class="progress-track indeterminate" id="progress-track-${esc(pkg.id)}">
                  <div class="progress-fill" id="progress-fill-${esc(pkg.id)}"></div>
                </div>
              </div>
            </article>`
        })
        .join('')
    : `<div class="empty-state">${runtimeLoading ? 'Verifying local runtime SHA-256 digests…' : 'Configure vodka.exe first to inspect runtimes.'}</div>`

  return `
    <div class="runtimes-stack">
      <section class="runtimes-header-bar">
        <div class="runtimes-summary">
          <div class="runtimes-summary-top">
            <span class="card-title">Verified Runtimes &amp; MFG-Unlocker</span>
            <span class="readiness-pill">
              <span class="dot ${verifiedCount === packages.length && packages.length > 0 ? 'ok' : 'warn'}"></span>
              <span>${verifiedCount}/${packages.length || 8} Verified</span>
            </span>
          </div>
          <div class="runtimes-dir">
            <span class="runtimes-dir-text" title="${esc(root || 'Not configured')}">${esc(root || 'Configure vodka.exe to set runtime directory')}</span>
            ${root ? `<button type="button" class="btn sm icon-only ghost" data-action="copy-runtime-dir" title="Copy runtime folder path" aria-label="Copy runtime folder path">${icons.copy}</button>` : ''}
          </div>
        </div>
        <div class="runtimes-top-actions">
          <button type="button" class="btn sm" data-action="refresh-runtimes"${runtimeLoading ? ' disabled' : ''}>
            ${icons.refresh}<span>Recheck</span>
          </button>
          <button type="button" class="btn sm" data-open-runtime-folder="" ${!root ? 'disabled' : ''}>
            ${icons.folder}<span>Open Folder</span>
          </button>
          <button type="button" class="btn primary sm" data-runtime="all" data-unavailable="${!canInstallAll}">
            ${icons.download}<span>${missingCount > 0 ? `Install Missing (${missingCount})` : 'All Verified'}</span>
          </button>
        </div>
      </section>

      <section class="card" id="runtime-list" aria-label="Runtime packages">
        ${listHtml}
      </section>
    </div>`
}

function drawRuntimeProgress(): void {
  for (const pkg of packages) {
    const slot = el('progress-' + pkg.id)
    const badge = el('badge-' + pkg.id)
    const dot = el('rt-dot-' + pkg.id)
    if (!slot || !badge) continue

    const update = runtimeProgress
    if (runtimeBusy && update?.id === pkg.id) {
      slot.hidden = false
      badge.dataset.status = 'Downloading'
      badge.innerHTML = renderRuntimeBadgeHtml('Downloading')
      if (dot) dot.className = 'dot live'

      const labelEl = el('progress-label-' + pkg.id)
      const pctEl = el('progress-pct-' + pkg.id)
      const track = el('progress-track-' + pkg.id)
      const fill = el('progress-fill-' + pkg.id)

      const sizeText = update.total
        ? `${formatBytes(update.bytes)} / ${formatBytes(update.total)}`
        : update.bytes > 0
          ? formatBytes(update.bytes)
          : ''
      if (labelEl) labelEl.textContent = sizeText ? `${update.message} · ${sizeText}` : update.message

      const hasTotal = update.total != null && update.total > 0
      const pct = hasTotal ? Math.min(100, Math.round((Math.min(update.bytes, update.total!) / update.total!) * 100)) : null
      if (pctEl) pctEl.textContent = pct != null ? `${pct}%` : '…'
      if (track && fill) {
        track.classList.toggle('indeterminate', !hasTotal)
        fill.style.width = pct != null ? `${pct}%` : '34%'
      }
    } else {
      slot.hidden = true
      badge.dataset.status = pkg.status
      badge.innerHTML = renderRuntimeBadgeHtml(pkg.status)
      if (dot) {
        dot.className = 'dot ' + (pkg.status === 'Verified' ? 'ok' : pkg.status === 'Installed' ? 'warn' : 'hollow')
      }
    }
  }
}

/* ============================================================================
 * CONSOLE VIEW
 * ============================================================================ */

function filteredLogs(): StoredLogLine[] {
  if (logFilter === 'all') return logLines
  return logLines.filter(line => line.category === logFilter)
}

function logFilterCounts(): { all: number; game: number; shaders: number } {
  let game = 0
  let shaders = 0
  for (const line of logLines) {
    if (line.category === 'shaders') shaders++
    else game++
  }
  return { all: logLines.length, game, shaders }
}

function formatPlainLog(line: StoredLogLine): string {
  return `[${line.timestamp}] [${line.source}] ${line.text}\n`
}

function createLogRowElement(line: StoredLogLine): HTMLDivElement {
  const row = document.createElement('div')
  row.className = 'log-row'
  row.dataset.source = line.source

  const time = document.createElement('span')
  time.className = 'log-time'
  time.textContent = line.timestamp

  const src = document.createElement('span')
  src.className = 'log-src'
  src.textContent = line.source === 'stdout' ? 'OUT' : line.source === 'stderr' ? 'ERR' : 'SYS'

  const msg = document.createElement('span')
  msg.className = 'log-msg'
  msg.textContent = line.text

  row.append(time, src, msg)
  return row
}

function updateConsoleFilterCounts(): void {
  const counts = logFilterCounts()
  const cAll = el('log-count-all')
  const cGame = el('log-count-game')
  const cShaders = el('log-count-shaders')
  if (cAll) cAll.textContent = String(counts.all)
  if (cGame) cGame.textContent = String(counts.game)
  if (cShaders) cShaders.textContent = String(counts.shaders)
  if (tab === 'System' && systemTab === 'console') {
    const meta = el('topbar-meta')
    if (meta) meta.textContent = getTopbarSubtitle()
  }
}

function renderConsole(): string {
  const counts = logFilterCounts()
  return `
    <div class="console-shell">
      <div class="console-toolbar">
        <div class="pill-bar" role="group" aria-label="Console output filter">
          <button type="button" class="filter-pill" data-log-filter="all" aria-pressed="${logFilter === 'all'}">
            <span>All</span><span class="filter-pill-count" id="log-count-all">${counts.all}</span>
          </button>
          <button type="button" class="filter-pill" data-log-filter="game" aria-pressed="${logFilter === 'game'}">
            <span>Game</span><span class="filter-pill-count" id="log-count-game">${counts.game}</span>
          </button>
          <button type="button" class="filter-pill" data-log-filter="shaders" aria-pressed="${logFilter === 'shaders'}">
            <span>Shaders</span><span class="filter-pill-count" id="log-count-shaders">${counts.shaders}</span>
          </button>
        </div>
        <div class="console-actions">
          <button type="button" class="filter-pill" id="toggle-autoscroll" data-action="toggle-autoscroll" aria-pressed="${autoScroll}">
            <span>Auto-scroll</span>
          </button>
          <button type="button" class="btn sm" id="copy-logs-btn" data-action="copy-logs">${icons.copy}<span>Copy</span></button>
          <button type="button" class="btn sm" data-action="clear-logs">Clear</button>
          <button type="button" class="btn sm primary" data-action="export-logs" title="Export sanitized diagnostic .zip bundle with stats, logs, crashes, and settings">${icons.download}<span>Export Logs</span></button>
          <button type="button" class="btn sm" data-action="open-logs">${icons.folder}<span>Open Folder</span></button>
        </div>
      </div>
      <div class="console-surface">
        <div class="console-output" id="log-console" role="log" aria-label="Process output" tabindex="0"></div>
        <button type="button" class="btn sm primary jump-latest" id="jump-latest" data-action="jump-latest" hidden>Jump to latest</button>
      </div>
    </div>`
}

function appendConsoleLines(lines: StoredLogLine[], reset = false): void {
  const output = el('log-console')
  if (!output) return

  const matching = logFilter === 'all' ? lines : lines.filter(l => l.category === logFilter)

  if (reset) {
    output.replaceChildren()
    if (!matching.length) {
      output.innerHTML = `<div class="console-empty">No ${logFilter === 'all' ? '' : logFilter + ' '}output yet. Launch the game or prepare shaders to stream live logs.</div>`
      return
    }
  } else {
    if (!matching.length) return
    const empty = output.querySelector('.console-empty')
    if (empty) empty.remove()
  }

  const fragment = document.createDocumentFragment()
  for (const line of matching) fragment.append(createLogRowElement(line))
  output.append(fragment)

  while (output.childElementCount > MAX_LOG_LINES) {
    output.firstElementChild?.remove()
  }

  if (autoScroll) {
    output.scrollTop = output.scrollHeight
    const jump = el('jump-latest')
    if (jump) jump.hidden = true
  }
}

async function refreshMods(): Promise<void> {
  modsLoading = true
  if (tab === 'Controls' && controlsTab === 'mods') drawControlsTabContent()
  try {
    modsInfo = await invoke<ModsInfo>('list_mods', { config })
  } catch (err) {
    setNotice(`Could not scan mods folder: ${String(err)}`, true)
  } finally {
    modsLoading = false
    if (tab === 'Controls' && controlsTab === 'mods') drawControlsTabContent()
  }
}

function renderExternalFg(): string {
  const hw = hardware
  const gpus = hw?.gpus ?? []
  const dgpu = gpus.find(g => !g.isIntegrated) ?? (hw?.gpu ? { name: hw.gpu, vramBytes: hw.vramBytes ?? 0, sharedBytes: 0, vendor: '', isIntegrated: false } : null)
  const igpu = gpus.find(g => g.isIntegrated) ?? null
  const hasDualGpu = Boolean(hw?.hasIgpu && igpu)

  const inEngineFgActive =
    config.launch.anrFrameGeneration !== 'off' ||
    config.launch.xessFrameGeneration !== 'off' ||
    (settingValue('frame_generation') !== 'default' && settingValue('frame_generation') !== 'off')
  const isBorderless = settingValue('window_mode') === 'borderless' || settingValue('window_mode') === 'default'
  const readyForLs = !inEngineFgActive && isBorderless && config.launch.allowTearing && !config.launch.vsync

  return `
    <div class="runtimes-stack">
      <section class="runtimes-header-bar">
        <div class="runtimes-summary">
          <div class="runtimes-summary-top">
            <span class="card-title">External Frame Generation · Lossless Scaling</span>
            <span class="readiness-pill">
              <span class="dot ${readyForLs ? 'ok' : 'warn'}"></span>
              <span>${readyForLs ? 'Allan Ready for External FG' : 'In-Engine FG or VSync Active'}</span>
            </span>
          </div>
          <div class="runtimes-summary-meta">
            Run <strong>LSFG 3.0</strong> externally on your secondary GPU / iGPU (Intel Iris Xe, UHD, Arc iGPU, or AMD Radeon 680M/780M) so your main dGPU spends 100% of its compute and VRAM on GTA VI.
          </div>
        </div>
        <div class="runtimes-top-actions">
          <button type="button" class="btn primary sm" data-action="prepare-external-fg">
            ${icons.spark}<span>Prepare Allan</span>
          </button>
          <button type="button" class="btn sm" data-action="open-link" data-link="lossless-scaling">
            ${icons.arrowRight}<span>Steam Store</span>
          </button>
        </div>
      </section>

      <section class="card" aria-label="Detected GPUs for Dual-GPU Offload">
        <div class="setup-row">
          <div class="setup-row-main">
            <div class="setup-row-head">
              <span class="card-title">Detected GPU Topology</span>
              <span class="readiness-pill">
                <span class="dot ${hasDualGpu ? 'ok' : 'hollow'}"></span>
                <span>${hasDualGpu ? 'Dual-GPU Offload Available' : 'Single GPU Detected'}</span>
              </span>
            </div>
            <div class="setup-row-detail">
              <strong>Render GPU (allan.exe):</strong> ${esc(dgpu ? compactGpuName(dgpu.name) : 'Detecting…')} ·
              <strong>Secondary / iGPU (LSFG):</strong> ${esc(igpu ? compactGpuName(igpu.name) : 'None detected (single-GPU LSFG still works)')}
            </div>
          </div>
          <label class="switch" title="Route Allan Launcher UI to iGPU and expose LARP_IGPU_OFFLOAD=1">
            <input type="checkbox" data-option="igpuOffload"${config.launch.igpuOffload ? ' checked' : ''}>
            <span class="switch-track"></span>
          </label>
        </div>
        <div class="setup-row">
          <div class="setup-row-main">
            <div class="setup-row-head">
              <span class="dot ${config.launch.igpuOffload ? 'ok' : 'hollow'}"></span>
              <span class="setup-row-title">iGPU Launcher &amp; System Offload</span>
            </div>
            <div class="setup-row-detail">
              Steers Allan Launcher's WebView2 GPU process to the integrated GPU (<code>--gpu-preference=low-power</code>) so it never takes VRAM or 3D cycles from your dGPU. Takes effect on next launcher restart.
            </div>
          </div>
        </div>
      </section>

      <section class="card" aria-label="Dual-GPU Lossless Scaling Setup Guide">
        <div class="setup-row">
          <div class="setup-row-main">
            <div class="setup-row-head">
              <span class="card-title">Step-by-Step Guide (Laptops &amp; Dual-GPU PCs)</span>
            </div>
            <div class="setup-row-detail">
              On gaming laptops (MUX Hybrid / Optimus) and desktops with an active iGPU, offloading LSFG to the iGPU avoids the 15–25% base-FPS tax of running Frame Generation on the same GPU as GTA VI.
            </div>
          </div>
        </div>
        <div class="setup-row">
          <div class="setup-row-main">
            <div class="setup-row-head">
              <span class="dot ok"></span>
              <span class="setup-row-title">1. Prepare Allan (1-Click Above)</span>
            </div>
            <div class="setup-row-detail">
              Disables Allan's in-engine DLSS / XeSS / ANR Frame Generation (never stack two frame generators), keeps <strong>Borderless Windowed</strong>, turns <strong>VSync Off</strong> and <strong>Allow Tearing On</strong>, and enables <strong>iGPU Offload</strong> if an iGPU is present.
            </div>
          </div>
        </div>
        <div class="setup-row">
          <div class="setup-row-main">
            <div class="setup-row-head">
              <span class="dot ok"></span>
              <span class="setup-row-title">2. Configure Lossless Scaling</span>
            </div>
            <div class="setup-row-detail">
              In Lossless Scaling: set <strong>Frame Generation → LSFG 3.0</strong>, <strong>Mode → Fixed 2×</strong> (or Adaptive to match your monitor refresh rate), <strong>Flow Scale → 50%–75%</strong> (lower Flow Scale keeps the iGPU under 80% load at 1080p/1440p), and <strong>Capture API → WGC</strong> (Windows 11 24H2+) or <strong>DXGI</strong>.
            </div>
          </div>
        </div>
        <div class="setup-row">
          <div class="setup-row-main">
            <div class="setup-row-head">
              <span class="dot ${hasDualGpu ? 'ok' : 'hollow'}"></span>
              <span class="setup-row-title">3. Select Your iGPU Inside Lossless Scaling</span>
            </div>
            <div class="setup-row-detail">
              Under <strong>Rendering → Preferred GPU</strong> in Lossless Scaling, pick your integrated GPU (${esc(igpu ? compactGpuName(igpu.name) : 'Intel Iris Xe / UHD / AMD Radeon Graphics')}). Keep <strong>allan.exe</strong> assigned to your High-Performance dGPU in Windows Settings → System → Display → Graphics.
            </div>
          </div>
        </div>
        <div class="setup-row">
          <div class="setup-row-main">
            <div class="setup-row-head">
              <span class="dot ok"></span>
              <span class="setup-row-title">4. Launch GTA VI &amp; Cap Base FPS</span>
            </div>
            <div class="setup-row-detail">
              Start GTA VI from Allan, wait for pipelines to load, then press <strong>Ctrl + Alt + S</strong> (default Lossless Scaling hotkey) while the game window is focused. For smoothest frame pacing, keep your dGPU below ~90% usage or cap base FPS to half your refresh rate (e.g. 30–37 FPS → 60–75 FPS).
            </div>
          </div>
        </div>
      </section>
    </div>`
}

function renderMods(): string {
  const info = modsInfo
  const list = info?.mods ?? []
  const activeCount = list.filter(m => m.enabled).length
  const masterOn = config.launch.modsEnabled

  const rows = list.length
    ? list.map(mod => `
        <div class="setup-row">
          <div class="setup-row-main">
            <div class="setup-row-head">
              <span class="dot ${mod.enabled && masterOn ? 'ok' : 'hollow'}"></span>
              <span class="setup-row-title">${esc(mod.displayName)}</span>
              <span class="readiness-pill"><span>.${esc(mod.kind.toUpperCase())}</span></span>
              <span class="readiness-pill"><span>${esc(formatBytes(mod.sizeBytes))}</span></span>
            </div>
            <div class="setup-row-detail">
              <code>${esc(mod.fileName)}</code> · ${mod.enabled ? (masterOn ? 'Loads automatically when allan.exe starts.' : 'Enabled on disk, paused by master Mods switch.') : 'Disabled (.off) — will not be loaded.'}
            </div>
          </div>
          <label class="switch" title="${mod.enabled ? 'Disable mod (renames to .off)' : 'Enable mod'}">
            <input type="checkbox" data-mod-toggle="${esc(mod.fileName)}"${mod.enabled ? ' checked' : ''}>
            <span class="switch-track"></span>
          </label>
        </div>`).join('')
    : `<div class="empty-state">${modsLoading ? 'Scanning mods folder…' : 'No .dll or .asi mods found yet. Click <strong>Add Mod</strong> or drop files into your <code>mods/</code> folder.'}</div>`

  return `
    <div class="runtimes-stack">
      <section class="runtimes-header-bar">
        <div class="runtimes-summary">
          <div class="runtimes-summary-top">
            <span class="card-title">Mods Manager</span>
            <span class="readiness-pill">
              <span class="dot ${masterOn ? (activeCount > 0 ? 'ok' : 'hollow') : 'warn'}"></span>
              <span>${!masterOn ? 'Mods Disabled (Safe Mode)' : `${activeCount} active / ${list.length} installed`}</span>
            </span>
          </div>
          <div class="runtimes-summary-meta">
            Loads <code>.dll</code> and <code>.asi</code> plugins from <code>${esc(info?.dir ?? 'mods/')}</code>. Toggling a mod off renames it to <code>.off</code> without deleting it.
          </div>
        </div>
        <div class="runtimes-top-actions">
          <button type="button" class="btn primary sm" data-action="add-mod">
            ${icons.upload}<span>Add Mod</span>
          </button>
          <button type="button" class="btn sm" data-action="open-mods-dir">
            ${icons.folder}<span>Open Folder</span>
          </button>
          <button type="button" class="btn sm" data-action="refresh-mods">
            ${icons.refresh}<span>Refresh</span>
          </button>
        </div>
      </section>

      <section class="card" aria-label="Master Mod Loader Control">
        <div class="setup-row">
          <div class="setup-row-main">
            <div class="setup-row-head">
              <span class="dot ${masterOn ? 'ok' : 'warn'}"></span>
              <span class="setup-row-title">Enable Mod Loader</span>
              ${info?.hasVicehook ? '<span class="readiness-pill"><span class="dot ok"></span><span>ViceHook.dll detected</span></span>' : ''}
            </div>
            <div class="setup-row-detail">
              Turn off to launch in clean Safe Mode (<code>LARP_NO_MODS=1</code>) for crash troubleshooting. When <code>ViceHook.dll</code> is present, Allan lets ViceHook load <code>.asi</code> scripts automatically.
            </div>
          </div>
          <label class="switch" title="Master switch for loading mods at startup">
            <input type="checkbox" data-option="modsEnabled"${masterOn ? ' checked' : ''}>
            <span class="switch-track"></span>
          </label>
        </div>
      </section>

      <section class="card" aria-label="Installed Mods">
        ${rows}
      </section>
    </div>`
}

/* ============================================================================
 * Main View Renderer
 * ============================================================================ */

function renderPane(): void {
  const canvas = el('canvas')
  const pane = el('pane')
  if (!canvas || !pane) return

  hideInfoPopover(true)
  canvas.classList.toggle('is-console', tab === 'System' && systemTab === 'console')
  pane.setAttribute('aria-labelledby', 'tab-' + tab)

  switch (tab) {
    case 'Play':
      pane.innerHTML = renderPlay()
      break
    case 'Settings':
      pane.innerHTML = renderSettings()
      drawSettingsTabContent()
      break
    case 'Controls':
      pane.innerHTML = renderControls()
      drawControlsTabContent()
      break
    case 'System':
      pane.innerHTML = renderSystem()
      drawSystemTabContent()
      break
    case 'FAQ':
      pane.innerHTML = renderFaq()
      drawFaqList()
      break
  }

  updateChrome()
}

function wireConsoleScroll(): void {
  const output = el('log-console')
  if (!output) return
  output.addEventListener('scroll', () => {
    const atBottom = output.scrollHeight - output.scrollTop - output.clientHeight < 36
    const jump = el('jump-latest')
    if (!atBottom && autoScroll) {
      autoScroll = false
      const btn = el('toggle-autoscroll')
      if (btn) btn.setAttribute('aria-pressed', 'false')
      if (jump) jump.hidden = false
    } else if (atBottom && !autoScroll) {
      if (jump) jump.hidden = true
    }
  })
}

/* ============================================================================
 * Backend Data Sync & IPC Actions
 * ============================================================================ */

async function refreshReady(): Promise<void> {
  const allKeys: (keyof Paths)[] = ['gameDir', 'larpExe', 'dataDir', 'cacheDir', 'loadingScreens', 'bindings', 'shaderReplace']
  const requiredKeys: (keyof Paths)[] = ['gameDir', 'larpExe', 'dataDir', 'cacheDir']
  const snapshot = allKeys.map(k => config.paths[k])

  const results = await Promise.allSettled(
    allKeys.map((key, i) => invoke<void>('check_path', { key, path: snapshot[i] })),
  )

  if (allKeys.some((k, i) => config.paths[k] !== snapshot[i])) return

  const wasReady = ready
  allKeys.forEach((key, i) => {
    const field = pathFields.find(f => f.key === key)!
    const raw = snapshot[i]
    const res = results[i]
    if (res.status === 'fulfilled') {
      if (field.optional && !raw) {
        pathStates[key] = { state: 'optional', detail: key === 'shaderReplace' || key === 'loadingScreens' ? 'Auto' : 'Optional' }
      } else {
        pathStates[key] = { state: 'ok', detail: field.optional ? 'Active' : 'Ready' }
      }
    } else {
      const reason = String(res.reason ?? 'Invalid path')
      pathStates[key] = {
        state: raw ? 'error' : 'missing',
        detail: raw ? reason : 'Not set',
      }
    }
  })

  ready = requiredKeys.every(k => pathStates[k].state === 'ok')
  if (tab === 'Play' && (wasReady !== ready || !ready)) {
    renderPane()
  } else if (tab === 'Play') {
    updateFactsBar()
    updateChrome()
  } else if (tab === 'System' && systemTab === 'game') {
    drawSystemTabContent()
  } else if (tab === 'Settings' && settingsTab === 'advanced') {
    drawSettingsTabContent()
    updateChrome()
  } else {
    updateChrome()
  }
}

async function refreshSettings(report = false): Promise<void> {
  if (savingCount > 0 || Object.keys(pendingSettingWrites).length > 0 || !config.paths.dataDir) return
  const request = ++settingsRequest
  try {
    const snapshot = await invoke<Values>('load_settings', { dataDir: config.paths.dataDir })
    if (request !== settingsRequest) return
    const changed = JSON.stringify(snapshot) !== JSON.stringify(values)
    values = snapshot
    if (changed) {
      if (tab === 'Play') updateQuickGraphics()
      else if (tab === 'Settings') refreshSettingsViewPreservingFocus()
    }
    if (report) setNotice('Reloaded settings.ini from disk.')
  } catch (error) {
    if (report && request === settingsRequest) setNotice(error, true)
  }
}

async function changePath(key: keyof Paths | 'mfgUnlocker', value: string): Promise<void> {
  const previous = key === 'mfgUnlocker' ? config.launch.mfgUnlocker : config.paths[key]
  if (value === previous) return
  const input = el<HTMLInputElement>('path-' + key)
  try {
    let finalValue = value
    let cacheNote: string | undefined
    if (key === 'cacheDir') {
      const res = await invoke<CacheResolution>('resolve_cache_dir', { path: value })
      finalValue = res.resolved
      if (res.discoveredSubfolder) {
        cacheNote = `${res.summary}: ${res.resolved}`
      } else if (res.hasShaders || res.hasPipelines) {
        cacheNote = `${res.summary} (${res.resolved})`
      }
    } else {
      await invoke<void>('check_path', { key, path: value })
    }
    if (key === 'dataDir') await flushSettingWrites()
    if (key === 'mfgUnlocker') config.launch.mfgUnlocker = finalValue
    else config.paths[key] = finalValue
    if (input) input.value = input.title = finalValue
    setNotice(cacheNote)
    await saveConfig(key === 'mfgUnlocker' ? 'Custom MFG DLL' : pathFields.find(f => f.key === key)?.label)

    if (key === 'dataDir') {
      settingsRequest++
      values = {}
      await refreshSettings()
      if (previous) {
        setNotice(`Data folder changed. Existing saves in "${previous}" were not moved — use PC Setup → Import Saves if you want to copy them here.`)
      }
    }
    if (key === 'bindings' || key === 'gameDir') {
      bindingsState = undefined
      await refreshBindings()
    }
    if (key === 'larpExe') {
      packages = []
      runtimesChecked = false
      runtimeRequest++
      void refreshRuntimes(tab === 'System' && systemTab === 'runtimes')
    }
    if (tab === 'Settings') drawSettingsTabContent()
    if (tab === 'System' && systemTab === 'game') drawSystemTabContent()
    if (tab === 'Play') updateQuickGraphics()
    await refreshReady()
  } catch (error) {
    if (input && (key === 'mfgUnlocker' ? config.launch.mfgUnlocker : config.paths[key]) === previous) {
      input.value = previous
    }
    setNotice(error, true)
  }
}

async function pickPath(key: keyof Paths | 'mfgUnlocker'): Promise<void> {
  const field = pathFields.find(f => f.key === key)
  const ext = key === 'mfgUnlocker' ? 'dll' : field?.ext
  const current = key === 'mfgUnlocker' ? config.launch.mfgUnlocker : config.paths[key]
  const chosen = await open({
    title: 'Select ' + (field?.label ?? 'MFG-Unlocker DLL'),
    directory: !ext,
    multiple: false,
    defaultPath: current || undefined,
    filters: ext ? [{ name: ext.toUpperCase() + ' files', extensions: [ext] }] : undefined,
  })
  if (typeof chosen === 'string') await changePath(key, chosen)
}

async function launchProcess(kind: ProcessKind): Promise<void> {
  if (isBusyProcess() || runtimeBusy) return
  if (kind === 'play' && !ready) return
  starting = true
  resetLiveMetrics(kind)
  updateChrome()
  setNotice()

  try {
    await flushSettingWrites()
    await Promise.all([configQueue, settingsQueue])
    await invoke<void>('start_process', { config, kind, changes: {} })
  } catch (error) {
    telemetry.startedAt = null
    setNotice(error, true)
  } finally {
    starting = false
    updateChrome()
  }
}

async function stopProcess(): Promise<void> {
  if (stopping || !process?.active) return
  stopping = true
  updateChrome()
  try {
    await invoke<void>('stop_process')
  } catch (error) {
    stopping = false
    setNotice(error, true)
    updateChrome()
  }
}

async function refreshRuntimes(rerender = true): Promise<void> {
  const request = ++runtimeRequest
  runtimeLoading = true
  if (rerender && tab === 'System' && systemTab === 'runtimes') drawSystemTabContent()
  try {
    const next = await invoke<Package[]>('runtime_status', { larpExe: config.paths.larpExe })
    if (request === runtimeRequest) {
      packages = next
      runtimesChecked = true
    }
  } catch (error) {
    if (request === runtimeRequest && rerender) setNotice(error, true)
  } finally {
    if (request === runtimeRequest) {
      runtimeLoading = false
      if (tab === 'System' && systemTab === 'runtimes') drawSystemTabContent()
      else if (tab === 'Play') {
        updateQuickGraphics()
        updateFactsBar()
      } else if (tab === 'Settings' && settingsTab === 'upscaling') {
        drawSettingsTabContent()
        updateChrome()
      } else {
        updateChrome()
      }
    }
  }
}

async function installRuntimeIds(ids: string[]): Promise<void> {
  if (runtimeBusy || isBusyProcess() || !config.paths.larpExe || !ids.length) return
  runtimeBusy = true
  runtimeRequest++
  runtimeLoading = false
  setNotice()
  updateChrome()

  try {
    const larpExe = config.paths.larpExe
    for (const id of ids) {
      runtimeProgress = { id, message: `Installing ${id}…`, bytes: 0, total: null }
      updateChrome()
      drawRuntimeProgress()
      packages = await invoke<Package[]>('install_runtimes', { larpExe, id })
    }
    runtimesChecked = true
    setNotice('Installed and verified DLSS Frame Gen + MFG-Unlocker runtimes.')
  } catch (error) {
    setNotice(error, true)
    await refreshRuntimes(false)
  } finally {
    runtimeBusy = false
    runtimeProgress = undefined
    if (tab === 'System' && systemTab === 'runtimes') drawSystemTabContent()
    else if (tab === 'Play') {
      updateQuickGraphics()
      updateFactsBar()
    } else if (tab === 'Settings') {
      drawSettingsTabContent()
      updateChrome()
    } else {
      updateChrome()
    }
  }
}

async function runRuntimeAction(act: string, id?: string): Promise<void> {
  if (runtimeBusy || isBusyProcess() || !config.paths.larpExe) return
  let files: string[] = []
  if (act === 'import') {
    const selection = await open({
      title: 'Import runtime files',
      multiple: true,
      filters: [{ name: 'Runtime files', extensions: ['dll', 'zip', 'nupkg', 'txt'] }],
    })
    files = Array.isArray(selection) ? selection : selection ? [selection] : []
    if (!files.length || runtimeBusy || isBusyProcess()) return
  }

  runtimeBusy = true
  runtimeRequest++
  runtimeLoading = false
  runtimeProgress = {
    id: id ?? (act === 'all' ? '' : act),
    message: 'Preparing…',
    bytes: 0,
    total: null,
  }
  updateChrome()
  drawRuntimeProgress()
  setNotice()

  try {
    const larpExe = config.paths.larpExe
    packages =
      act === 'import'
        ? await invoke<Package[]>('import_runtime', { larpExe, id, files })
        : await invoke<Package[]>('install_runtimes', { larpExe, id: act === 'all' ? null : act })
    runtimesChecked = true
    setNotice(act === 'import' ? 'Verified and imported runtime files.' : 'Runtime installation complete.')
  } catch (error) {
    setNotice(error, true)
    await refreshRuntimes(false)
  } finally {
    runtimeBusy = false
    runtimeProgress = undefined
    if (tab === 'System' && systemTab === 'runtimes') drawSystemTabContent()
    else if (tab === 'Play') {
      updateQuickGraphics()
      updateFactsBar()
    } else if (tab === 'Settings') {
      drawSettingsTabContent()
      updateChrome()
    } else {
      updateChrome()
    }
  }
}

async function openRuntimeFolderDialog(pkgId: string): Promise<void> {
  const root = larpRootDir()
  if (!root) return
  const pkg = packages.find(p => p.id === pkgId)
  const targetDir = pkg && pkg.status !== 'Missing' && pkg.folder ? `${root}\\${pkg.folder}` : root
  try {
    await open({
      title: pkg ? `${pkg.title} — ${targetDir}` : `Runtime Directory — ${root}`,
      directory: true,
      multiple: false,
      defaultPath: targetDir,
    })
  } catch {
    await open({
      title: `Runtime Directory — ${root}`,
      directory: true,
      multiple: false,
      defaultPath: root,
    })
  }
}

/* ============================================================================
 * Settings Mutation & Presets
 * ============================================================================ */

function setLaunchOptionValue(key: keyof LaunchOptions, value: string | boolean | number | null): void {
  Object.assign(config.launch, { [key]: value })
  if (key === 'resolution' && typeof value === 'string' && isUltrawideResolution(value)) {
    config.launch.ultrawide = true
  }
  if (key === 'xessFrameGeneration' && value !== 'off') config.launch.useMfgUnlocker = true
  if (key === 'console') dropNativeOnSeriesS()
  const field = launchFields.find(f => f.key === key)
  const label = key === 'resolution' ? 'Resolution' : field?.label ?? key
  const valStr = typeof value === 'boolean' ? (value ? 'On' : 'Off') : value == null ? 'Default' : formatChoiceLabel(String(value))
  const savePromise = saveConfig(`${label}: ${valStr}`).catch(() => undefined)
  if (key === 'saveProfile') {
    void savePromise.then(() => refreshSaveProfiles())
  }
  refreshSettingsViewPreservingFocus()
}

function handleLaunchInput(target: HTMLInputElement | HTMLSelectElement, key: keyof LaunchOptions): void {
  if (!target.reportValidity()) return
  const field = launchFields.find(f => f.key === key)
  let value: string | boolean | number | null = target.value
  if (target instanceof HTMLInputElement) {
    if (target.type === 'checkbox') value = target.checked
    else if (target.type === 'number' || target.type === 'range') {
      value = target.value === '' ? null : target.valueAsNumber
    }
  } else if (key === 'subrenderWorkers') {
    value = Number(target.value)
  }
  if (
    typeof value === 'number' &&
    (!Number.isFinite(value) || (field?.control === 'integer' && !Number.isSafeInteger(value)))
  ) {
    setNotice(`Enter a valid number for ${field?.label ?? key}.`, true)
    return
  }
  if (typeof value === 'number' && field?.control === 'slider') {
    const min = field.min ?? value
    const max = field.max ?? value
    value = Number(Math.min(max, Math.max(min, value)).toFixed(3))
  }
  setLaunchOptionValue(key, value)
}

function applyBestPreset(): void {
  const nvidia = isNvidiaGpu()
  if (nvidia) {
    config.launch.useMfgUnlocker = true
    void saveConfig('MFG-Unlocker: On').catch(() => undefined)
    pendingSettingWrites.upscaler = 'dlss'
    pendingSettingWrites.upscaler_mode = 'quality'
    pendingSettingWrites.frame_generation = '2x'
    pendingSettingWrites.frame_generator = 'dlss'
    pendingSettingWrites.reflex = 'on'
    values.upscaler = 'dlss'
    values.upscaler_mode = 'quality'
    values.frame_generation = '2x'
    values.frame_generator = 'dlss'
    values.reflex = 'on'
    void flushSettingWrites('DLSS Quality + DLSS FG 2× + Reflex')
  } else {
    pendingSettingWrites.upscaler = 'fsr'
    pendingSettingWrites.upscaler_mode = 'quality'
    pendingSettingWrites.frame_generation = '2x'
    pendingSettingWrites.frame_generator = 'fsr'
    values.upscaler = 'fsr'
    values.upscaler_mode = 'quality'
    values.frame_generation = '2x'
    values.frame_generator = 'fsr'
    void flushSettingWrites('FSR Quality + FSR FG 2×')
  }
  refreshSettingsViewPreservingFocus()
}

async function resetKeybinds(): Promise<void> {
  capturingBind = null
  savingCount++
  updateSyncPill()
  try {
    const payload = await invoke<BindingsPayload>('reset_bindings', {
      bindingsPath: config.paths.bindings,
      gameDir: config.paths.gameDir,
    })
    bindingsState = payload.bindings
    bindingsPath = payload.path
    bindingsExists = payload.exists
    bindingsError = undefined
    if (!config.paths.bindings && payload.path) {
      config.paths.bindings = payload.path
      await invoke<void>('save_config', { config })
    }
    if (tab === 'Controls' && controlsTab === 'keybinds') drawControlsTabContent()
    flashSaved('Keybinds reset')
  } catch (error) {
    setNotice(error, true)
  } finally {
    savingCount = Math.max(0, savingCount - 1)
    updateSyncPill()
  }
}

async function resetActiveSettingsTab(): Promise<void> {
  if (settingsTab === 'external_fg') return

  const resetKeys = (keys: string[]) => {
    let launchChanged = false
    for (const key of keys) {
      if (key === 'resolution') {
        config.launch.resolution = boot.defaultLaunch.resolution
        launchChanged = true
        continue
      }
      const def = definitions.get(key)
      if (def && !def.launchOnly) {
        delete values[key]
        pendingSettingWrites[key] = 'default'
      } else if (key in boot.defaultLaunch) {
        Object.assign(config.launch, { [key]: boot.defaultLaunch[key as keyof LaunchOptions] })
        launchChanged = true
      }
    }
    return launchChanged
  }

  let launchChanged = false
  let tabLabel = ''
  if (settingsTab === 'graphics') {
    tabLabel = 'Graphics'
    launchChanged = resetKeys([...graphicsTabFields, ...postfxFields, ...worldFields])
  } else if (settingsTab === 'upscaling') {
    tabLabel = 'Upscaling & Frame Gen'
    launchChanged = resetKeys(upscalingTabFields)
  } else if (settingsTab === 'advanced') {
    tabLabel = 'Advanced'
    const allAdv = [
      ...advancedEngineFields,
      ...advancedOverrideFields,
      ...[...definitions.values()].filter(d => d.advanced).map(d => d.key),
    ]
    launchChanged = resetKeys(allAdv)
  }

  drawSettingsTabContent()
  if (launchChanged) await saveConfig(`${tabLabel} reset`)
  await flushSettingWrites(`${tabLabel} reset`)
}

/* ============================================================================
 * PC Setup
 * ============================================================================ */

let setupChecks: SetupCheck[] = []
let setupLoading = false
let setupBusy: string | null = null
let setupResults: Record<string, string> = {}
let saveSources: SaveSource[] | null = null
let savesExtra: string | null = null

/** Mirrors `pcsetup::recommended_preset` (Rust): console and texture detail by VRAM. */
function recommendedPreset(): { console: string; texture: string } | null {
  const gb = (hardware?.vramBytes ?? 0) / 2 ** 30
  if (gb <= 0) return null
  if (gb < 7) return { console: 'series-s', texture: '2 levels down' }
  if (gb < 11) return { console: 'series-s', texture: 'default' }
  return null
}

async function refreshSetup(): Promise<void> {
  if (setupLoading) return
  setupLoading = true
  if (tab === 'System' && systemTab === 'setup') drawSystemTabContent()
  try {
    const [checks, saves] = await Promise.all([
      invoke<SetupCheck[]>('pc_checks', {
        config,
        console: config.launch.console,
        texture: settingValue('texture_detail'),
      }),
      config.paths.dataDir
        ? invoke<SaveSource[]>('find_saves', { dataDir: config.paths.dataDir, extra: savesExtra })
        : Promise.resolve([] as SaveSource[]),
    ])
    setupChecks = checks
    saveSources = saves
  } catch (error) {
    setNotice(error, true)
  } finally {
    setupLoading = false
    if (tab === 'System' && systemTab === 'setup') drawSystemTabContent()
    updateSetupBadge()
  }
}

function updateSetupBadge(): void {
  updateSystemBadges()
}

async function applySetupFix(id: string): Promise<boolean> {
  setupBusy = id
  if (tab === 'System' && systemTab === 'setup') drawSystemTabContent()
  try {
    if (id === 'preset') {
      const preset = recommendedPreset()
      if (preset) {
        if (config.launch.console !== preset.console) {
          config.launch.console = preset.console
          await saveConfig('Console: Series S')
        }
        dropNativeOnSeriesS()
        if (preset.texture !== 'default' && settingValue('texture_detail') !== preset.texture) {
          saveTitleSetting('texture_detail', preset.texture, 'Texture Detail')
          await flushSettingWrites('Recommended settings')
        }
      }
      setupResults[id] = 'Recommended settings applied.'
    } else if (id === 'gpu') {
      await invoke<void>('open_link', { name: 'larpcity-releases' })
    } else if (id === 'driver') {
      await invoke<void>('open_link', { name: 'nvidia-driver' })
    } else {
      setupResults[id] = await invoke<string>('pc_fix', { config, id })
    }
    return true
  } catch (error) {
    setupResults[id] = String(error)
    return false
  } finally {
    setupBusy = null
  }
}

async function applyAllSetupFixes(): Promise<void> {
  // Links (AMD notice, driver page) are not fixes: leave them to their buttons.
  const fixable = setupChecks.filter(c => c.fix && c.id !== 'gpu' && c.id !== 'driver')
  for (const check of fixable) await applySetupFix(check.id)
  await refreshSetup()
  const reboot = fixable.some(c => c.reboot)
  setNotice(reboot ? 'Recommended fixes applied. Restart Windows so the pagefile / GPU scheduling changes take effect.' : 'Recommended fixes applied.')
}

function renderSetupRow(check: SetupCheck): string {
  const dot = check.status === 'ok' ? 'ok' : check.status === 'info' ? 'hollow' : 'warn'
  const label = check.status === 'ok' ? 'OK' : check.status === 'bad' ? 'Fix needed' : check.status === 'warn' ? 'Recommended' : 'Info'
  const busy = setupBusy === check.id
  const result = setupResults[check.id]
  const flags = [check.admin ? 'asks for admin' : '', check.reboot ? 'needs a restart' : ''].filter(Boolean).join(' · ')
  return `
    <article class="runtime-row setup-row" data-status="${esc(check.status)}">
      <div class="runtime-info">
        <div class="runtime-title-line">
          <span class="dot ${dot}"></span>
          <h2 class="runtime-title">${esc(check.title)}</h2>
          <span class="runtime-tag setup-tag-${esc(check.status)}">${label}</span>
        </div>
        <p class="runtime-detail">${esc(check.detail)}</p>
        ${result ? `<p class="runtime-files-note">${esc(result)}</p>` : ''}
      </div>
      <div class="runtime-actions">
        ${
          check.fix
            ? `<button type="button" class="btn sm ${check.status === 'bad' ? 'primary' : ''}" data-action="setup-fix" data-fix="${esc(check.id)}"${busy || setupBusy ? ' disabled' : ''} title="${esc(flags)}">
                ${busy ? icons.refresh : icons.check}<span>${esc(busy ? 'Applying…' : check.fix)}</span>
              </button>`
            : ''
        }
        ${flags && check.fix ? `<span class="setup-flags">${esc(flags)}</span>` : ''}
      </div>
    </article>`
}

function renderSaves(): string {
  if (!config.paths.dataDir) return ''
  const list = saveSources ?? []
  const rows = list.length
    ? list
        .map(src => {
          const when = src.newest ? new Date(src.newest * 1000).toLocaleString() : 'unknown date'
          return `
            <article class="runtime-row">
              <div class="runtime-info">
                <div class="runtime-title-line">
                  <span class="dot ok"></span>
                  <h2 class="runtime-title">${esc(src.label)}</h2>
                  <span class="runtime-tag">${src.slots} save${src.slots === 1 ? '' : 's'}</span>
                </div>
                <p class="runtime-detail">${esc(src.dataDir)} · newest ${esc(when)}</p>
                ${setupResults['saves:' + src.dataDir] ? `<p class="runtime-files-note">${esc(setupResults['saves:' + src.dataDir])}</p>` : ''}
              </div>
              <div class="runtime-actions">
                <button type="button" class="btn sm primary" data-action="saves-import" data-source="${esc(src.dataDir)}"${setupBusy ? ' disabled' : ''}>
                  ${icons.download}<span>Import saves</span>
                </button>
              </div>
            </article>`
        })
        .join('')
    : `<div class="empty-state">${saveSources === null ? 'Looking for LarpCity saves…' : 'No LarpCity saves found automatically. Pick the LarpCity folder (the one with larp.exe or its data folder).'}</div>`
  return `
    <section class="runtimes-header-bar">
      <div class="runtimes-summary">
        <div class="runtimes-summary-top">
          <span class="card-title">Coming from LarpCity?</span>
        </div>
        <div class="runtimes-dir"><span class="runtimes-dir-text">Bring your story saves over. Your current Allan saves are backed up first, never deleted.</span></div>
      </div>
      <div class="runtimes-top-actions">
        <button type="button" class="btn sm" data-action="export-savegame" title="Export current savegame profile as a portable .allansave archive">${icons.upload}<span>Export .allansave</span></button>
        <button type="button" class="btn sm" data-action="import-savegame" title="Import a .allansave or .zip savegame archive into the active profile">${icons.download}<span>Import .allansave</span></button>
        <button type="button" class="btn sm" data-action="saves-browse">${icons.folder}<span>Pick LarpCity folder</span></button>
      </div>
    </section>
    <section class="card" aria-label="LarpCity saves">${rows}</section>`
}

function renderAboutPc(): string {
  const hw = hardware
  const cpu = hw?.cpuName || `${hw?.logicalCores ?? 0} logical threads`
  const ramTotal = hw?.ramTotalBytes ? formatBytes(hw.ramTotalBytes) : 'Unknown'
  const ramAvail = hw?.ramAvailBytes ? formatBytes(hw.ramAvailBytes) : ''
  const commitTotal = hw?.pagefileTotalBytes ? formatBytes(hw.pagefileTotalBytes) : ''
  const ramText = ramAvail
    ? `${ramTotal} (${ramAvail} free${commitTotal ? ` · ${commitTotal} commit` : ''})`
    : ramTotal
  const screenW = Math.round(window.screen.width * (window.devicePixelRatio || 1))
  const screenH = Math.round(window.screen.height * (window.devicePixelRatio || 1))
  const displayText = `${screenW} × ${screenH}${window.devicePixelRatio && window.devicePixelRatio !== 1 ? ` (${Math.round(window.devicePixelRatio * 100)}% DPI)` : ''}`
  const gpus = hw?.gpus && hw.gpus.length > 0
    ? hw.gpus
    : hw?.gpu
      ? [{ name: hw.gpu, vramBytes: hw.vramBytes ?? 0, sharedBytes: 0, vendor: '', isIntegrated: false }]
      : []
  const gpuRows = gpus.length
    ? gpus.map((g, idx) => {
        const kind = g.isIntegrated ? 'iGPU' : idx === 0 ? 'Primary dGPU' : 'dGPU'
        const mem = g.vramBytes > 0 ? formatBytes(g.vramBytes) : g.sharedBytes > 0 ? `${formatBytes(g.sharedBytes)} shared` : ''
        return `
          <div class="setup-row">
            <div class="setup-row-main">
              <div class="setup-row-head">
                <span class="dot ${g.isIntegrated ? 'hollow' : 'ok'}"></span>
                <span class="setup-row-title">${esc(kind)} · ${esc(g.name)}</span>
                ${mem ? `<span class="readiness-pill"><span>${esc(mem)}</span></span>` : ''}
              </div>
              <div class="setup-row-detail">${g.isIntegrated ? 'Available for Launcher UI offload and QuickSync / media encoding.' : 'Active Direct3D 12 rendering adapter for allan.exe.'}</div>
            </div>
          </div>`
      }).join('')
    : `<div class="setup-row"><div class="setup-row-main"><div class="setup-row-title">GPU: Detecting…</div></div></div>`

  return `
    <section class="card" aria-label="About This PC">
      <div class="setup-row">
        <div class="setup-row-main">
          <div class="setup-row-head">
            <span class="card-title">About This PC</span>
            <span class="readiness-pill">
              <span class="dot ${hw?.hasIgpu ? 'ok' : 'hollow'}"></span>
              <span>${hw?.hasIgpu ? 'Dual-GPU (iGPU Offload Ready)' : 'Single GPU'}</span>
            </span>
          </div>
          <div class="setup-row-detail">
            <strong>CPU:</strong> ${esc(cpu)} (${hw?.logicalCores ?? 0} threads) ·
            <strong>RAM:</strong> ${esc(ramText)} ·
            <strong>Display:</strong> ${esc(displayText)} ·
            <strong>OS:</strong> ${esc(hw?.os ?? 'Windows')}
          </div>
        </div>
        <div class="runtimes-top-actions">
          <button type="button" class="btn sm" data-action="export-profile"><span>Export Profile</span></button>
          <button type="button" class="btn sm" data-action="import-profile"><span>Import Profile</span></button>
        </div>
      </div>
      ${gpuRows}
    </section>`
}

function renderSetup(): string {
  const problems = setupChecks.filter(c => c.status === 'bad' || c.status === 'warn')
  const fixable = setupChecks.filter(c => c.fix && c.id !== 'gpu' && c.id !== 'driver')
  const needsAdmin = fixable.some(c => c.admin)
  const list = setupChecks.length
    ? setupChecks.map(renderSetupRow).join('')
    : `<div class="empty-state">${setupLoading ? 'Checking your PC…' : 'Press Recheck to check your PC.'}</div>`
  return `
    <div class="runtimes-stack">
      <section class="runtimes-header-bar">
        <div class="runtimes-summary">
          <div class="runtimes-summary-top">
            <span class="card-title">PC Setup</span>
            <span class="readiness-pill">
              <span class="dot ${problems.length ? 'warn' : setupChecks.length ? 'ok' : 'hollow'}"></span>
              <span>${setupLoading ? 'Checking…' : problems.length ? `${problems.length} to look at` : setupChecks.length ? 'All good' : 'Not checked'}</span>
            </span>
          </div>
          <div class="runtimes-dir"><span class="runtimes-dir-text">${needsAdmin ? 'Some fixes ask for administrator approval once. ' : ''}Nothing changes until you press a button.</span></div>
        </div>
        <div class="runtimes-top-actions">
          <button type="button" class="btn sm" data-action="setup-recheck"${setupLoading ? ' disabled' : ''}>${icons.refresh}<span>Recheck</span></button>
          <button type="button" class="btn primary sm" data-action="setup-apply-all"${!fixable.length || setupBusy || setupLoading ? ' disabled' : ''}>
            ${icons.check}<span>${fixable.length ? `Apply Fixes (${fixable.length})` : 'All Clear'}</span>
          </button>
        </div>
      </section>
      ${renderAboutPc()}
      <section class="card" id="pc-checks-list" aria-label="PC checks">${list}</section>
      ${renderSaves()}
    </div>`
}

function selectTab(next: Tab, focus = false): void {
  hideInfoPopover(true)
  if (tab !== next) {
    tab = next
    if (notice && !notice.error) setNotice()
    renderPane()
    const canvas = el('canvas')
    if (canvas) canvas.scrollTop = 0
    if (tab === 'Settings' || tab === 'Play') void refreshSettings()
    if (tab === 'Controls' && controlsTab === 'mods') void refreshMods()
    if (tab === 'System') {
      if (systemTab === 'runtimes' && !runtimeBusy) void refreshRuntimes()
      if (systemTab === 'setup') void refreshSetup()
    }
  }
  if (focus) el('tab-' + next)?.focus()
}

/* ============================================================================
 * Named Actions
 * ============================================================================ */

async function runAction(name: string, triggerBtn?: HTMLButtonElement): Promise<void> {
  switch (name) {
    case 'dismiss-notice':
      setNotice()
      break
    case 'close-popover':
      hideInfoPopover(true)
      break
    case 'notice-open-setup':
    case 'faq-open-setup':
      openSystemSubTab('setup')
      break
    case 'faq-open-runtimes':
      openSystemSubTab('runtimes')
      break
    case 'faq-open-external-fg':
      openGraphicsSubTab('external_fg')
      break
    case 'faq-open-mods':
      openControlsSubTab('mods')
      break
    case 'notice-open-graphics':
    case 'faq-open-graphics':
      openGraphicsSubTab('graphics')
      break
    case 'faq-open-play':
      selectTab('Play')
      break
    case 'clear-faq-search': {
      faqSearch = ''
      const inp = el<HTMLInputElement>('faq-search')
      if (inp) {
        inp.value = ''
        inp.focus()
      }
      drawFaqList()
      break
    }
    case 'reset-keybinds':
      await resetKeybinds()
      break
    case 'hero-play':
    case 'topbar-launch':
      if (process?.active) await stopProcess()
      else await launchProcess('play')
      break
    case 'stop-process':
      await stopProcess()
      break
    case 'rail-status':
      if (process?.active || process?.failed) openSystemSubTab('console')
      else selectTab('Play')
      break
    case 'win-min':
      await getCurrentWindow().minimize()
      break
    case 'win-max':
      await getCurrentWindow().toggleMaximize()
      await syncWindowMaxState()
      break
    case 'win-close':
      await getCurrentWindow().close()
      break
    case 'clear-search': {
      search = ''
      const inp = el<HTMLInputElement>('setting-search')
      if (inp) {
        inp.value = ''
        inp.focus()
      }
      drawSettingsTabContent()
      break
    }
    case 'apply-best-preset':
      applyBestPreset()
      break
    case 'install-dlss-fg': {
      const stack = dlssFgStackState()
      const toInstall = stack.missingIds.length ? stack.missingIds : ['streamline', 'mfg']
      await installRuntimeIds(toInstall)
      if (isNvidiaGpu()) {
        applyBestPreset()
      }
      break
    }
    case 'reload-settings':
      await refreshSettings(true)
      break
    case 'reload-bindings':
      capturingBind = null
      await refreshBindings(true)
      break
    case 'reset-tab':
      await resetActiveSettingsTab()
      break
    case 'refresh-runtimes':
      await refreshRuntimes()
      break
    case 'copy-runtime-dir': {
      const dir = larpRootDir()
      if (!dir) break
      await navigator.clipboard.writeText(dir)
      setNotice('Copied runtime directory path.')
      break
    }
    case 'toggle-autoscroll': {
      autoScroll = !autoScroll
      if (triggerBtn) triggerBtn.setAttribute('aria-pressed', String(autoScroll))
      if (autoScroll) {
        const output = el('log-console')
        if (output) output.scrollTop = output.scrollHeight
        const jump = el('jump-latest')
        if (jump) jump.hidden = true
      }
      break
    }
    case 'jump-latest': {
      autoScroll = true
      const toggleBtn = el('toggle-autoscroll')
      if (toggleBtn) toggleBtn.setAttribute('aria-pressed', 'true')
      const output = el('log-console')
      if (output) output.scrollTop = output.scrollHeight
      const jump = el('jump-latest')
      if (jump) jump.hidden = true
      break
    }
    case 'copy-logs': {
      const visible = filteredLogs()
      if (!visible.length) break
      await navigator.clipboard.writeText(visible.map(formatPlainLog).join(''))
      if (triggerBtn) {
        const prev = triggerBtn.innerHTML
        triggerBtn.innerHTML = `${icons.check}<span>Copied</span>`
        window.setTimeout(() => {
          triggerBtn.innerHTML = prev
        }, 1400)
      }
      break
    }
    case 'clear-logs':
      logLines = []
      updateConsoleFilterCounts()
      appendConsoleLines([], true)
      setNotice()
      break
    case 'open-logs':
      await invoke<void>('open_logs')
      break
    case 'export-logs': {
      try {
        const now = new Date()
        const pad = (n: number) => String(n).padStart(2, '0')
        const stamp = `${now.getFullYear()}${pad(now.getMonth() + 1)}${pad(now.getDate())}-${pad(now.getHours())}${pad(now.getMinutes())}${pad(now.getSeconds())}`
        const ver = formatAllanVersion(boot?.appVersion)
        const picked = await save({
          title: 'Export Allan Diagnostic Logs',
          defaultPath: `allan-logs-v${ver}-${stamp}.zip`,
          filters: [{ name: 'Diagnostic Archive (ZIP)', extensions: ['zip'] }],
        })
        if (!picked) break
        const sessionSummary = lastSession ? formatSessionSummaryText(lastSession) : null
        const liveConsole = logLines.length ? logLines.map(formatPlainLog).join('') : null
        const res = await invoke<ExportLogsResult>('export_logs_bundle', {
          config,
          path: picked,
          sessionSummary,
          liveConsole,
        })
        setNotice(
          `Diagnostic logs exported (${res.filesIncluded.length} files · ${formatBytes(res.sizeBytes)}): ${baseName(res.path)} — ready to share.`,
        )
      } catch (err) {
        setNotice(`Could not export logs: ${String(err)}`, true)
      }
      break
    }
    case 'clear-last-session':
      saveLastSession(null)
      updateLastSessionCard()
      break
    case 'toggle-gpu-profile': {
      config.launch.profileGpuPasses = !config.launch.profileGpuPasses
      await saveConfig(
        config.launch.profileGpuPasses
          ? 'GPU Pass Profiler armed for next session (LARP_CARD_TIMES=1 — auto-resets Off on exit).'
          : 'GPU Pass Profiler turned Off.',
      )
      updateLastSessionCard()
      if (tab === 'Settings' && settingsTab === 'advanced') drawSettingsTabContent()
      break
    }
    case 'export-savegame': {
      try {
        const profile = config.launch.saveProfile || 'default'
        const now = new Date()
        const pad = (n: number) => String(n).padStart(2, '0')
        const stamp = `${now.getFullYear()}${pad(now.getMonth() + 1)}${pad(now.getDate())}-${pad(now.getHours())}${pad(now.getMinutes())}`
        const picked = await save({
          title: `Export Savegame (${profile})`,
          defaultPath: `gtavi-${profile}-${stamp}.allansave`,
          filters: [{ name: 'Allan Savegame Archive (.allansave)', extensions: ['allansave'] }],
        })
        if (!picked) break
        const res = await invoke<ExportSaveResult>('export_savegame', {
          config,
          profile,
          path: picked,
          note: null,
        })
        await refreshSaveProfiles()
        setNotice(
          `Savegame exported (${res.fileCount} file${res.fileCount === 1 ? '' : 's'} · ${formatBytes(res.archiveBytes)} SHA-256 verified): ${baseName(res.path)}`,
        )
      } catch (err) {
        setNotice(`Could not export savegame: ${String(err)}`, true)
      }
      break
    }
    case 'import-savegame': {
      try {
        const profile = config.launch.saveProfile || 'default'
        const picked = await open({
          title: `Import Savegame into '${profile}'`,
          multiple: false,
          directory: false,
          filters: [
            { name: 'Allan Savegame / ZIP Archive', extensions: ['allansave', 'zip'] },
          ],
        })
        const path = typeof picked === 'string' ? picked : null
        if (!path) break
        const res = await invoke<ImportSaveResult>('import_savegame', {
          config,
          profile,
          path,
        })
        await refreshSaveProfiles()
        const verifiedTag = res.verifiedManifest ? 'SHA-256 verified' : 'ZIP archive'
        setNotice(
          `Imported ${res.fileCount} save file${res.fileCount === 1 ? '' : 's'} (${formatBytes(res.totalBytes)}, ${verifiedTag}) into '${res.profile}'. Previous saves were safely backed up to .prev.`,
        )
      } catch (err) {
        setNotice(`Could not import savegame: ${String(err)}`, true)
      }
      break
    }
    case 'open-link':
      await invoke<void>('open_link', { name: triggerBtn?.dataset.link ?? '' })
      break
    case 'setup-recheck':
      setupResults = {}
      await refreshSetup()
      break
    case 'setup-fix': {
      const id = triggerBtn?.dataset.fix ?? ''
      if (id) {
        await applySetupFix(id)
        await refreshSetup()
      }
      break
    }
    case 'setup-apply-all':
      await applyAllSetupFixes()
      break
    case 'saves-browse': {
      const chosen = await open({ title: 'Select your LarpCity folder', directory: true, multiple: false })
      if (typeof chosen === 'string') {
        savesExtra = chosen
        await refreshSetup()
        if (!(saveSources ?? []).length) setNotice('No saves found in that folder (looked for data\\7952987A\\saves).', true)
      }
      break
    }
    case 'saves-import': {
      const source = triggerBtn?.dataset.source ?? ''
      if (source && config.paths.dataDir) {
        setupBusy = 'saves'
        renderPane()
        try {
          setupResults['saves:' + source] = await invoke<string>('import_saves', { source, dataDir: config.paths.dataDir })
        } catch (error) {
          setupResults['saves:' + source] = String(error)
        } finally {
          setupBusy = null
          renderPane()
        }
      }
      break
    }
    case 'auto-config-balanced':
    case 'auto-config-high-fps': {
      const mode = name === 'auto-config-high-fps' ? 'high_fps' : 'balanced'
      try {
        const res = await invoke<{ config: Config; settings: Values; summary: string }>('apply_auto_config', { mode })
        config = res.config
        values = res.settings
        renderPane()
        setNotice(res.summary)
      } catch (err) {
        setNotice(`Auto-Config failed: ${String(err)}`, true)
      }
      break
    }
    case 'export-profile': {
      try {
        const picked = await save({
          title: 'Export Allan Profile',
          defaultPath: 'allan-profile.json',
          filters: [{ name: 'Allan Profile', extensions: ['json'] }],
        })
        if (!picked) break
        const saved = await invoke<string>('export_profile', { path: picked })
        setNotice(`Profile exported to ${saved}`)
      } catch (err) {
        setNotice(`Export failed: ${String(err)}`, true)
      }
      break
    }
    case 'import-profile': {
      try {
        const picked = await open({
          title: 'Import Allan Profile',
          multiple: false,
          directory: false,
          filters: [{ name: 'Allan Profile', extensions: ['json'] }],
        })
        const path = typeof picked === 'string' ? picked : null
        if (!path) break
        config = await invoke<Config>('import_profile', { path })
        renderPane()
        setNotice('Profile imported (your local paths were preserved).')
      } catch (err) {
        setNotice(`Import failed: ${String(err)}`, true)
      }
      break
    }
    case 'prepare-external-fg': {
      config.launch.anrFrameGeneration = 'off'
      config.launch.xessFrameGeneration = 'off'
      config.launch.allowTearing = true
      config.launch.vsync = false
      if (hardware?.hasIgpu) {
        config.launch.igpuOffload = true
      }
      saveTitleSetting('frame_generation', 'off')
      saveTitleSetting('window_mode', 'borderless')
      await saveConfig('External FG preset')
      renderPane()
      setNotice(
        hardware?.hasIgpu
          ? 'Allan configured for Lossless Scaling (in-engine FG off, Borderless, Allow Tearing on, iGPU Offload on).'
          : 'Allan configured for Lossless Scaling (in-engine FG off, Borderless, Allow Tearing on, VSync off).',
      )
      break
    }
    case 'add-mod': {
      try {
        const picked = await open({
          title: 'Add GTA VI Mod (.dll / .asi)',
          multiple: false,
          directory: false,
          filters: [{ name: 'Mods', extensions: ['dll', 'asi'] }],
        })
        const source = typeof picked === 'string' ? picked : null
        if (!source) break
        modsInfo = await invoke<ModsInfo>('add_mod', { config, source })
        renderPane()
        setNotice(`Added ${baseName(source)} to mods/.`)
      } catch (err) {
        setNotice(`Could not add mod: ${String(err)}`, true)
      }
      break
    }
    case 'open-mods-dir': {
      try {
        await invoke<void>('open_mods_dir', { config })
      } catch (err) {
        setNotice(`Could not open mods folder: ${String(err)}`, true)
      }
      break
    }
    case 'refresh-mods':
      await refreshMods()
      break
    case 'check-update':
      if (updateInfo?.updateAvailable && !updateDismissed) {
        await installUpdate()
      } else {
        await checkForUpdates(true)
      }
      break
    case 'install-update':
      await installUpdate()
      break
    case 'dismiss-update':
      updateDismissed = true
      drawUpdateUi()
      break
  }
}

/* ============================================================================
 * Auto-Updater (GitHub Releases: LadrilloEnBici/Allan)
 * ============================================================================ */

function drawUpdateUi(): void {
  const version = formatAllanVersion(boot?.appVersion)
  const railBtn = el<HTMLButtonElement>('rail-update-btn')
  if (railBtn) {
    railBtn.disabled = updateChecking || updateInstalling
    railBtn.classList.toggle('has-update', Boolean(updateInfo?.updateAvailable))
    if (updateInstalling) {
      railBtn.innerHTML = `<span class="dot live"></span><span class="rail-update-ver">Sync</span>`
    } else if (updateChecking) {
      railBtn.innerHTML = `<span class="rail-update-ver">v${esc(version)}</span><span class="rail-update-label">…</span>`
    } else if (updateInfo?.updateAvailable) {
      const latest = formatAllanVersion(updateInfo.latestVersion)
      railBtn.innerHTML = `<span class="dot live"></span><span class="rail-update-ver">v${esc(latest)}</span>`
      railBtn.title = `Allan v${latest}${updateInfo.isHotfix ? ' hotfix' : ''} is available — click to download and install`
    } else {
      railBtn.innerHTML = `<span class="rail-update-ver">v${esc(version)}</span>`
      railBtn.title = `Allan v${version} — click to check GitHub (LadrilloEnBici/Allan) for updates`
    }
  }

  const banner = el('update-banner')
  if (!banner) return
  const show = updateInstalling || (Boolean(updateInfo?.updateAvailable) && !updateDismissed)
  banner.hidden = !show
  if (!show) return

  if (updateInstalling) {
    const p = updateProgress
    const msg = p?.message || 'Preparing update…'
    const hasTotal = p?.total != null && p.total > 0
    const pct = hasTotal ? Math.min(100, Math.round((p!.bytes / p!.total!) * 100)) : null
    const detail =
      p?.stage === 'downloading' && hasTotal
        ? `${formatBytes(p.bytes)} / ${formatBytes(p.total!)} (${pct}%)`
        : p?.stage === 'downloading' && p.bytes > 0
          ? formatBytes(p.bytes)
          : ''
    banner.innerHTML = `
      <div class="update-banner-head">
        <div class="update-banner-copy">
          <strong>${esc(msg)}</strong>
          ${detail ? `<small>${esc(detail)}</small>` : ''}
        </div>
      </div>
      <div class="update-banner-track${pct == null ? ' indeterminate' : ''}">
        <div class="update-banner-fill" style="width:${pct ?? 35}%"></div>
      </div>`
    return
  }

  if (updateInfo?.updateAvailable) {
    const latestVer = formatAllanVersion(updateInfo.latestVersion)
    const curVer = formatAllanVersion(updateInfo.currentVersion)
    const sizeText = updateInfo.assetSize ? ` · ${formatBytes(updateInfo.assetSize)}` : ''
    const busy = isBusyProcess() || runtimeBusy
    const badge = updateInfo.isHotfix
      ? `<span class="update-pill is-hotfix">Hotfix</span>`
      : `<span class="update-pill">New</span>`
    const highlights = (updateInfo.highlights ?? []).slice(0, 2)
    const highlightsHtml = highlights.length
      ? `<ul class="update-banner-highlights">${highlights.map(item => `<li>${esc(item)}</li>`).join('')}</ul>`
      : ''
    banner.innerHTML = `
      <div class="update-banner-head">
        <div class="update-banner-copy">
          <div class="update-banner-title-row">
            <strong>Allan v${esc(latestVer)} ${updateInfo.isHotfix ? 'hotfix ' : ''}is available</strong>
            ${badge}
          </div>
          <small>Installed v${esc(curVer)}${esc(sizeText)} · Verified with SHA-256 from ${esc(updateInfo.source ?? 'GitHub')}</small>
        </div>
        <div class="update-banner-actions">
          <button type="button" class="btn sm ghost" data-action="open-link" data-link="allan-releases">Notes</button>
          <button type="button" class="btn sm ghost" data-action="dismiss-update">Later</button>
          <button type="button" class="btn sm primary" data-action="install-update"${busy ? ' disabled' : ''}>
            <span>Update &amp; Restart</span>
          </button>
        </div>
      </div>
      ${highlightsHtml}`
  }
}

async function checkForUpdates(manual: boolean): Promise<void> {
  if (updateChecking || updateInstalling) return
  if (manual && updateInfo?.updateAvailable && updateDismissed) {
    updateDismissed = false
    drawUpdateUi()
    return
  }
  updateChecking = true
  drawUpdateUi()
  try {
    const info = await invoke<UpdateInfo>('check_update')
    updateInfo = info
    if (info.updateAvailable) {
      updateDismissed = false
    } else if (manual) {
      setNotice(`Allan v${formatAllanVersion(info.currentVersion)} is up to date.`)
    }
  } catch (error) {
    if (manual) setNotice(error, true)
  } finally {
    updateChecking = false
    drawUpdateUi()
  }
}

async function installUpdate(): Promise<void> {
  if (updateInstalling) return
  if (isBusyProcess()) {
    setNotice('Stop Allan before installing an update.', true)
    return
  }
  if (runtimeBusy) {
    setNotice('Wait for runtime installation to finish before updating.', true)
    return
  }
  updateInstalling = true
  updateDismissed = false
  updateProgress = { stage: 'checking', message: 'Starting update…', bytes: 0, total: null }
  updateChrome()
  try {
    await invoke<UpdateInfo>('install_update', { larpExe: config.paths.larpExe })
  } catch (error) {
    updateInstalling = false
    updateProgress = undefined
    setNotice(error, true)
    updateChrome()
  }
}

/* ============================================================================
 * Event Delegation & Keyboard Navigation
 * ============================================================================ */

function wireEvents(): void {
  app.addEventListener('click', async event => {
    const target = event.target as HTMLElement

    const infoBtn = target.closest<HTMLButtonElement>('.info-trigger')
    if (infoBtn) {
      event.preventDefault()
      event.stopPropagation()
      if (popoverPinned && popoverAnchor === infoBtn) {
        hideInfoPopover(true)
      } else {
        showInfoPopover(infoBtn, true)
      }
      return
    }

    if (popoverPinned && !target.closest('#info-popover')) {
      hideInfoPopover(true)
    }

    const button = target.closest<HTMLButtonElement>('button')
    if (!button) return

    try {
      if (button.dataset.uiMode) {
        setUiMode(button.dataset.uiMode as UiMode)
        return
      } else if (button.dataset.uiScale) {
        writeUiScale(button.dataset.uiScale)
        for (const b of document.querySelectorAll<HTMLButtonElement>('[data-ui-scale]')) {
          b.setAttribute('aria-pressed', String(b.dataset.uiScale === button.dataset.uiScale))
        }
        await applyUiScale()
        return
      } else if (button.dataset.kbCancel) {
        capturingBind = null
        drawControlsTabContent()
        return
      } else if (button.dataset.kbBindEsc) {
        commitCapturedKey('Esc')
        return
      } else if (button.dataset.kbCapture) {
        const action = button.dataset.kbCapture
        const index = button.dataset.kbIndex !== undefined ? Number.parseInt(button.dataset.kbIndex, 10) : null
        capturingBind = { action, index: Number.isNaN(index as number) ? null : index }
        drawControlsTabContent()
        return
      } else if (button.dataset.kbRemove && button.dataset.kbIndex !== undefined && bindingsState) {
        const action = button.dataset.kbRemove
        const idx = Number.parseInt(button.dataset.kbIndex, 10)
        const list = [...(bindingsState.keys[action] ?? [])]
        if (idx >= 0 && idx < list.length) {
          list.splice(idx, 1)
          bindingsState.keys[action] = list
          drawControlsTabContent()
          void persistBindings('Keybind removed')
        }
        return
      } else if (button.dataset.kbSprint && bindingsState) {
        bindingsState.sprintMode = button.dataset.kbSprint as SprintMode
        drawControlsTabContent()
        void persistBindings('Sprint mode saved')
        return
      } else if (button.dataset.kbPrompts && bindingsState) {
        bindingsState.prompts = button.dataset.kbPrompts as PromptStyle
        drawControlsTabContent()
        void persistBindings('Button prompts saved')
        return
      } else if (button.dataset.kbAutocenter && bindingsState) {
        bindingsState.vehicleAutoCenter = button.dataset.kbAutocenter as AutoCenterMode
        drawControlsTabContent()
        void persistBindings('Vehicle auto-center saved')
        return
      } else if (button.dataset.jumpSettings) {
        openGraphicsSubTab(button.dataset.jumpSettings as SettingsTab)
      } else if (button.dataset.jumpControls) {
        openControlsSubTab(button.dataset.jumpControls as ControlsTab)
      } else if (button.dataset.jumpSystem) {
        openSystemSubTab(button.dataset.jumpSystem as SystemTab)
      } else if (button.dataset.tab) {
        capturingBind = null
        selectTab(button.dataset.tab as Tab)
      } else if (button.dataset.settingsTab) {
        capturingBind = null
        if (search) {
          search = ''
          const inp = el<HTMLInputElement>('setting-search')
          if (inp) inp.value = ''
          const g = el<HTMLInputElement>('global-search')
          if (g) g.value = ''
        }
        settingsTab = button.dataset.settingsTab as SettingsTab
        drawSettingsTabContent()
        updateChrome()
        const canvas = el('canvas')
        if (canvas) canvas.scrollTop = 0
      } else if (button.dataset.controlsTab) {
        openControlsSubTab(button.dataset.controlsTab as ControlsTab)
      } else if (button.dataset.systemTab) {
        openSystemSubTab(button.dataset.systemTab as SystemTab)
      } else if (button.dataset.faqCat) {
        faqCategory = button.dataset.faqCat as FaqCategoryId
        drawFaqList()
      } else if (button.dataset.action) {
        await runAction(button.dataset.action, button)
      } else if (button.dataset.pick) {
        await pickPath(button.dataset.pick as keyof Paths | 'mfgUnlocker')
      } else if (button.dataset.clearPath) {
        await changePath(button.dataset.clearPath as keyof Paths | 'mfgUnlocker', '')
      } else if (button.dataset.process) {
        await launchProcess(button.dataset.process as ProcessKind)
      } else if (button.dataset.runtime) {
        await runRuntimeAction(button.dataset.runtime, button.dataset.package)
      } else if (button.dataset.openRuntimeFolder !== undefined) {
        await openRuntimeFolderDialog(button.dataset.openRuntimeFolder)
      } else if (button.dataset.segKind && button.dataset.segKey && button.dataset.segValue !== undefined) {
        const kind = button.dataset.segKind
        const key = button.dataset.segKey
        const val = button.dataset.segValue
        if (kind === 'setting') {
          saveTitleSetting(key, val)
          refreshSettingsViewPreservingFocus()
        } else {
          const typed = key === 'subrenderWorkers' ? Number.parseInt(val, 10) : val
          setLaunchOptionValue(key as keyof LaunchOptions, typed)
        }
      } else if (button.dataset.revertKind && button.dataset.revertKey) {
        const kind = button.dataset.revertKind
        const key = button.dataset.revertKey
        if (kind === 'setting') {
          saveTitleSetting(key, 'default')
          refreshSettingsViewPreservingFocus()
        } else if (key === 'mfgUnlocker') {
          await changePath('mfgUnlocker', '')
        } else {
          const defVal = boot.defaultLaunch[key as keyof LaunchOptions]
          setLaunchOptionValue(key as keyof LaunchOptions, defVal)
        }
      } else if (button.dataset.logFilter) {
        logFilter = button.dataset.logFilter as LogFilter
        for (const b of document.querySelectorAll<HTMLButtonElement>('[data-log-filter]')) {
          b.setAttribute('aria-pressed', String(b.dataset.logFilter === logFilter))
        }
        appendConsoleLines(logLines, true)
      }
    } catch (error) {
      setNotice(error, true)
    }
  })

  app.addEventListener('change', event => {
    const target = event.target as HTMLInputElement | HTMLSelectElement
    if (target.dataset.launcherLanguage) {
      const nextLang = setLanguage(target.value) as Language
      config.language = nextLang
      syncShellTranslations()
      renderPane()
      updateChrome()
      void saveConfig(t('Launcher Language')).catch(() => undefined)
    } else if (target.dataset.path) {
      void changePath(target.dataset.path as keyof Paths | 'mfgUnlocker', target.value.trim())
    } else if (target.dataset.setting) {
      saveTitleSetting(target.dataset.setting, target.value)
      refreshSettingsViewPreservingFocus()
    } else if (target.dataset.option) {
      handleLaunchInput(target, target.dataset.option as keyof LaunchOptions)
      if (tab === 'Settings' && settingsTab === 'external_fg') drawSettingsTabContent()
      else if (tab === 'Controls' && controlsTab === 'mods') drawControlsTabContent()
    } else if (target.dataset.modToggle) {
      const fileName = target.dataset.modToggle
      const enable = (target as HTMLInputElement).checked
      void invoke<ModsInfo>('toggle_mod', { config, fileName, enable })
        .then(updated => {
          modsInfo = updated
          drawControlsTabContent()
          setNotice(`${enable ? 'Enabled' : 'Disabled'} ${fileName}.`)
        })
        .catch(err => {
          setNotice(`Could not toggle mod: ${String(err)}`, true)
          void refreshMods()
        })
    } else if (target.dataset.optionRange) {
      handleLaunchInput(target, target.dataset.optionRange as keyof LaunchOptions)
    } else if (target.dataset.kbBool && bindingsState) {
      const key = target.dataset.kbBool as
        | 'nativeAim'
        | 'invertY'
        | 'menuMouse'
        | 'keyboardDriving'
        | 'nativeActions'
        | 'wheelWeaponSwitch'
      bindingsState[key] = (target as HTMLInputElement).checked
      void persistBindings('Saved')
    } else if (target.dataset.kbNum && bindingsState) {
      const key = target.dataset.kbNum as 'aimSensitivity' | 'sensitivity'
      const parsed = Number.parseFloat(target.value)
      if (Number.isFinite(parsed) && parsed > 0) {
        bindingsState[key] =
          key === 'aimSensitivity'
            ? Math.min(0.05, Math.max(0.00005, parsed))
            : Math.min(5, Math.max(0.005, parsed))
        drawControlsTabContent()
        void persistBindings('Sensitivity saved')
      } else {
        target.value = String(bindingsState[key])
      }
    }
  })

  app.addEventListener('input', event => {
    const target = event.target as HTMLInputElement

    if (target.id === 'faq-search') {
      faqSearch = target.value
      drawFaqList()
    } else if (target.id === 'setting-search') {
      if (!search.trim()) untestedOpen = !!el<HTMLDetailsElement>('advanced-disclosure')?.open
      search = target.value
      const g = el<HTMLInputElement>('global-search')
      if (g && g.value !== search) g.value = search
      const caret = target.selectionStart
      drawSettingsTabContent()
      const nextInp = el<HTMLInputElement>('setting-search')
      if (nextInp) {
        nextInp.focus()
        if (caret != null) nextInp.setSelectionRange(caret, caret)
      }
    } else if (target.dataset.slider) {
      const key = target.dataset.slider
      const idx = Number.parseInt(target.value, 10)
      if (key === 'upscaler_sharpening') {
        const steps = ['off', '0.1', '0.2', '0.3', '0.4', '0.5', '0.6', '0.7', '0.8', '0.9', '1']
        saveTitleSetting(key, steps[idx] ?? 'default', undefined, 180)
        syncSliderInPlace(key)
      } else if (key === 'gamma') {
        saveTitleSetting(key, String(idx), undefined, 180)
        syncSliderInPlace(key)
      }
    } else if (target.dataset.optionRange) {
      const key = target.dataset.optionRange as keyof LaunchOptions
      const parsed = Number.parseFloat(target.value)
      if (Number.isFinite(parsed)) {
        const min = Number.parseFloat(target.min)
        const max = Number.parseFloat(target.max)
        const pct = max > min ? Math.max(0, Math.min(100, ((parsed - min) / (max - min)) * 100)) : 0
        target.style.setProperty('--fill', `${pct}%`)
        const numInput = document.querySelector<HTMLInputElement>(`input[data-option="${key}"]`)
        if (numInput) numInput.value = String(Number(parsed.toFixed(3)))
      }
    } else if (target.dataset.kbRange && bindingsState) {
      const key = target.dataset.kbRange as 'aimSensitivity' | 'sensitivity'
      const parsed = Number.parseFloat(target.value)
      if (Number.isFinite(parsed) && parsed > 0) {
        bindingsState[key] = parsed
        const min = Number.parseFloat(target.min)
        const max = Number.parseFloat(target.max)
        const pct = Math.max(0, Math.min(100, ((parsed - min) / (max - min)) * 100))
        target.style.setProperty('--fill', `${pct}%`)
        const numInput = document.querySelector<HTMLInputElement>(`input[data-kb-num="${key}"]`)
        if (numInput) numInput.value = String(parsed)
        scheduleBindingsSave('Sensitivity saved')
      }
    } else if (target.dataset.kbBool && bindingsState) {
      const key = target.dataset.kbBool as
        | 'nativeAim'
        | 'invertY'
        | 'menuMouse'
        | 'keyboardDriving'
        | 'nativeActions'
        | 'wheelWeaponSwitch'
      bindingsState[key] = (target as HTMLInputElement).checked
      void persistBindings('Saved')
    } else if (target.dataset.kbNum && bindingsState) {
      const key = target.dataset.kbNum as 'aimSensitivity' | 'sensitivity'
      const parsed = Number.parseFloat(target.value)
      if (Number.isFinite(parsed) && parsed > 0) {
        bindingsState[key] =
          key === 'aimSensitivity'
            ? Math.min(0.05, Math.max(0.00005, parsed))
            : Math.min(5, Math.max(0.005, parsed))
        drawControlsTabContent()
        void persistBindings('Sensitivity saved')
      } else {
        target.value = String(bindingsState[key])
      }
    }
  })

  /* Hover-safe floating `!` info popover delegation */
  app.addEventListener('mouseover', event => {
    const target = event.target as HTMLElement | null
    if (!target) return
    if (target.closest('#info-popover')) {
      window.clearTimeout(popoverHideTimer)
      return
    }
    const trigger = target.closest<HTMLButtonElement>('.info-trigger')
    if (!trigger) return
    if (popoverPinned && popoverAnchor === trigger) return
    window.clearTimeout(popoverHideTimer)
    window.clearTimeout(popoverShowTimer)
    popoverShowTimer = window.setTimeout(() => {
      if (!popoverPinned) showInfoPopover(trigger, false)
    }, 150)
  })

  app.addEventListener('mouseout', event => {
    const target = event.target as HTMLElement | null
    const related = event.relatedTarget as HTMLElement | null
    if (!target) return
    if (target.closest('.info-trigger') || target.closest('#info-popover')) {
      if (related && (related.closest('.info-trigger') || related.closest('#info-popover'))) return
      window.clearTimeout(popoverShowTimer)
      if (!popoverPinned) {
        window.clearTimeout(popoverHideTimer)
        popoverHideTimer = window.setTimeout(() => hideInfoPopover(false), 180)
      }
    }
  })

  app.addEventListener(
    'scroll',
    () => {
      if (!popoverAnchor) return
      if (popoverPinned) positionInfoPopover(popoverAnchor)
      else hideInfoPopover(true)
    },
    true,
  )

  app.addEventListener(
    'toggle',
    event => {
      const target = event.target as HTMLElement
      if (target.id === 'advanced-disclosure') {
        untestedOpen = (target as HTMLDetailsElement).open
      } else if (target.id === 'kb-look-disclosure') {
        lookKeysOpen = (target as HTMLDetailsElement).open
      } else if (target instanceof HTMLDetailsElement && target.dataset.faqId) {
        if (target.open) openFaqIds.add(target.dataset.faqId)
        else openFaqIds.delete(target.dataset.faqId)
      }
    },
    true,
  )

  document.addEventListener(
    'keydown',
    event => {
      if (event.key === 'Escape' && popoverAnchor) {
        hideInfoPopover(true)
      }
      if (capturingBind) {
        event.preventDefault()
        event.stopPropagation()
        if (event.key === 'Escape') {
          capturingBind = null
          drawControlsTabContent()
          return
        }
        const token = domKeyToToken(event)
        if (token) commitCapturedKey(token)
        return
      }

    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k') {
      event.preventDefault()
      const globalInp = el<HTMLInputElement>('global-search')
      if (globalInp) {
        globalInp.focus()
        globalInp.select()
        return
      }
      if (tab !== 'Settings') selectTab('Settings')
      const inp = el<HTMLInputElement>('setting-search')
      inp?.focus()
      inp?.select()
      return
    }

    if (!(event.target instanceof HTMLElement) || !event.target.closest('.rail-nav[role="tablist"]')) return
    const tabIds = TABS.map(t => t.id)
    const index = tabIds.indexOf(tab)
    switch (event.key) {
      case 'ArrowUp':
      case 'ArrowLeft':
        selectTab(tabIds[(index + tabIds.length - 1) % tabIds.length], true)
        break
      case 'ArrowDown':
      case 'ArrowRight':
        selectTab(tabIds[(index + 1) % tabIds.length], true)
        break
      case 'Home':
        selectTab(tabIds[0], true)
        break
      case 'End':
        selectTab(tabIds[tabIds.length - 1], true)
        break
      default:
        return
    }
    event.preventDefault()
  }, true)

  document.addEventListener(
    'mousedown',
    event => {
      if (!capturingBind) return
      const target = event.target as HTMLElement | null
      if (target?.closest('[data-kb-cancel], [data-kb-bind-esc]')) return
      event.preventDefault()
      event.stopPropagation()
      const token = mouseButtonToToken(event.button)
      if (token) commitCapturedKey(token)
    },
    true,
  )

  document.addEventListener(
    'contextmenu',
    event => {
      if (capturingBind) {
        event.preventDefault()
      }
    },
    true,
  )

  document.addEventListener(
    'wheel',
    event => {
      if (!capturingBind || event.deltaY === 0) return
      event.preventDefault()
      event.stopPropagation()
      commitCapturedKey(event.deltaY < 0 ? 'WheelUp' : 'WheelDown')
    },
    { capture: true, passive: false },
  )

  window.addEventListener('focus', () => {
    void refreshSettings()
  })

  window.setInterval(() => {
    if (!document.hidden && (tab === 'Settings' || tab === 'Play')) {
      void refreshSettings()
    }
  }, 2500)

  window.setInterval(() => {
    if (!process?.active || !telemetry.startedAt) return
    updateTopbarLiveChip()
    updateHeroLiveReadout()
    updateShaderDrawer()
    const statusText = el('rail-status-text')
    if (statusText && process.kind === 'play') {
      statusText.textContent = `Running · ${formatDuration(Date.now() - telemetry.startedAt)}`
    }
  }, 1000)
}

/* ============================================================================
 * Shell Bootstrap
 * ============================================================================ */

/* ============================================================================
 * UI Scale: "Auto" stays at crisp 100% native DPI regardless of window size
 * (maximizing expands and reorders layouts horizontally instead of enlarging
 * buttons or fonts). Users can still pick a fixed zoom (90%–130%) if desired.
 * ============================================================================ */

const UI_SCALE_KEY = 'vodka.uiScale'
const UI_SCALE_CHOICES: [string, string][] = [
  ['auto', 'Auto (100%)'],
  ['0.9', '90%'],
  ['1', '100%'],
  ['1.15', '115%'],
  ['1.3', '130%'],
]
let appliedZoom = 0

function readUiScale(): string {
  try {
    const value = localStorage.getItem(UI_SCALE_KEY)
    return value && UI_SCALE_CHOICES.some(([v]) => v === value) ? value : 'auto'
  } catch {
    return 'auto'
  }
}

function writeUiScale(value: string): void {
  try {
    localStorage.setItem(UI_SCALE_KEY, value)
  } catch {
    // storage unavailable: the choice lasts for this session only
  }
}

async function autoUiZoom(): Promise<number> {
  return 1
}

async function applyUiScale(): Promise<void> {
  const pref = readUiScale()
  const zoom = pref === 'auto' ? await autoUiZoom() : Number(pref)
  if (!Number.isFinite(zoom) || Math.abs(zoom - appliedZoom) < 0.001) return
  appliedZoom = zoom
  try {
    await getCurrentWebview().setZoom(zoom)
  } catch {
    // outside Tauri (vite dev in a browser): CSS zoom is close enough
    document.documentElement.style.zoom = String(zoom)
  }
}

function renderUiScaleControl(): string {
  const current = readUiScale()
  return `<div class="segmented" role="radiogroup" aria-label="Interface size">${UI_SCALE_CHOICES.map(
    ([value, label]) =>
      `<button type="button" class="seg-btn" data-ui-scale="${value}" aria-pressed="${value === current}">${label}</button>`,
  ).join('')}</div>`
}

async function syncWindowMaxState(): Promise<void> {
  try {
    const maximized = await getCurrentWindow().isMaximized()
    const frame = el('app-frame')
    if (frame) frame.classList.toggle('is-maximized', maximized)
    const btn = el<HTMLButtonElement>('win-max-btn')
    if (btn) {
      btn.innerHTML = maximized ? icons.winRestore : icons.winMax
      btn.setAttribute('aria-label', maximized ? 'Restore window' : 'Maximize window')
      btn.title = maximized ? 'Restore' : 'Maximize'
    }
  } catch {
    // Ignore when running outside Tauri window context
  }
}

function syncShellTranslations(): void {
  for (const item of TABS) {
    const labelEl = document.querySelector<HTMLElement>(`#tab-${item.id} .nav-label`)
    if (labelEl) labelEl.textContent = t(item.label)
  }
  const fluxerTitle = document.querySelector<HTMLElement>('.rail-link.fluxer strong')
  if (fluxerTitle) fluxerTitle.textContent = t('Join Fluxer')
  const fluxerSub = document.querySelector<HTMLElement>('.rail-link.fluxer small')
  if (fluxerSub) fluxerSub.textContent = t('VODKA community')
  const kofiTitle = document.querySelector<HTMLElement>('.rail-link.kofi strong')
  if (kofiTitle) kofiTitle.textContent = t('Support VODKA')
  const kofiSub = document.querySelector<HTMLElement>('.rail-link.kofi small')
  if (kofiSub) kofiSub.textContent = t('Buy me a Ko-fi')
  const updateLabel = document.querySelector<HTMLElement>('#rail-update-btn .rail-update-label')
  if (updateLabel && !updateInfo?.updateAvailable && !updateInstalling) {
    updateLabel.textContent = t('Check updates')
  }
  const shadersSpan = document.querySelector<HTMLElement>('.actionbar [data-process="shaders"] span')
  if (shadersSpan) shadersSpan.textContent = t('Prepare Shaders')
  const drawerTitle = document.querySelector<HTMLElement>('.drawer-head-title span')
  if (drawerTitle) drawerTitle.textContent = t('Palette Studio')
}

function mountShell(): void {
  app.innerHTML = `
    <div class="app-frame" id="app-frame">
      <div class="titlebar" data-tauri-drag-region>
        <div class="titlebar-brand" data-tauri-drag-region>
          <img class="titlebar-icon" src="${allanMark}" alt="" draggable="false" data-tauri-drag-region />
          <span class="titlebar-text" data-tauri-drag-region>Allan</span>
        </div>
        <div class="win-controls" aria-label="Window controls">
          <button type="button" class="win-btn" data-action="win-min" title="Minimize" aria-label="Minimize window">${icons.winMin}</button>
          <button type="button" class="win-btn" id="win-max-btn" data-action="win-max" title="Maximize" aria-label="Maximize window">${icons.winMax}</button>
          <button type="button" class="win-btn close" data-action="win-close" title="Close" aria-label="Close window">${icons.winClose}</button>
        </div>
      </div>

      <div class="shell">
        <aside class="rail" aria-label="Launcher navigation">
          <div class="wordmark" data-tauri-drag-region aria-label="Allan" title="Allan — GTA VI Runtime">
            <img class="wordmark-mark" src="${allanMark}" alt="Allan" draggable="false" data-tauri-drag-region />
          </div>
          <nav class="rail-nav" role="tablist" aria-orientation="vertical" aria-label="Primary views">
            ${TABS.map(
              item => `
              <button type="button" class="nav-item" id="tab-${item.id}" role="tab"
                data-tab="${item.id}" aria-controls="pane" aria-selected="${item.id === tab}" title="${esc(item.label)}">
                <span class="nav-icon-pill">
                  ${item.icon}
                  ${item.id === 'System' ? '<span class="nav-pill" id="nav-badge-system" hidden>0</span>' : ''}
                  ${item.id === 'System' ? '<span class="dot live nav-live-dot" id="nav-dot-system" hidden></span>' : ''}
                </span>
                <span class="nav-label">${item.label}</span>
              </button>`,
            ).join('')}
          </nav>
          <div class="rail-footer">
            <div class="rail-progress-card" id="rail-progress-card" hidden>
              <span class="rail-progress-pct" id="rail-progress-pct">0%</span>
              <div class="rail-progress-bar">
                <div class="rail-progress-fill" id="rail-progress-fill" style="width:0%"></div>
              </div>
            </div>
            <button type="button" class="rail-update-btn" id="rail-update-btn" data-action="check-update" title="Check for updates">
              <span class="rail-update-ver">v56</span>
            </button>
          </div>
        </aside>

        <div class="workspace">
          <div class="top-utility-bar">
            <label class="global-search-wrap" for="global-search">
              ${icons.search}
              <input id="global-search" class="global-search-input" type="search"
                placeholder="Search any setting (Simple &amp; Advanced)…" autocomplete="off" spellcheck="false" />
              <kbd class="global-search-kbd">Ctrl K</kbd>
            </label>
            <div class="top-utility-actions">
              <div class="ui-mode-switch" id="ui-mode-toggle" role="radiogroup" aria-label="Interface complexity">
                <button type="button" class="ui-mode-btn" data-ui-mode="simple" aria-pressed="${uiMode === 'simple'}" title="Show essential everyday controls only">Simple</button>
                <button type="button" class="ui-mode-btn" data-ui-mode="advanced" aria-pressed="${uiMode === 'advanced'}" title="Show GPU Lab, RT Boosters, VRAM Offload &amp; Engine Overrides">Advanced</button>
              </div>
              <button type="button" class="util-icon-btn" data-action="open-logs" title="Open Logs Folder" aria-label="Open Logs Folder">${icons.folder}</button>
              <button type="button" class="util-btn" data-process="shaders" title="Translate and cache shaders ahead of play">
                ${icons.shaders}<span>Prepare Shaders</span>
              </button>
            </div>
          </div>
          <main class="canvas" id="canvas">
            <div class="canvas-inner">
              <header class="page-head">
                <h1 class="page-title" id="topbar-title">Play</h1>
                <p class="page-meta" id="topbar-meta"></p>
              </header>
              <div class="update-banner" id="update-banner" role="region" aria-label="Allan update" hidden></div>
              <div class="notice" id="notice" role="status" hidden></div>
              <div id="pane" role="tabpanel"></div>
            </div>
          </main>
        </div>
      </div>

      <div class="info-popover" id="info-popover" role="dialog" aria-label="Setting help" hidden></div>

      <footer class="actionbar">
        <button type="button" class="foot-status" data-action="rail-status" title="Show details">
          <span class="dot" id="rail-status-dot"></span>
          <span class="rail-status-text" id="rail-status-text" aria-live="polite">Initializing…</span>
          <span class="live-chip" id="topbar-live-chip" hidden>
            <span class="dot live"></span>
            <span class="live-chip-label" id="topbar-live-label"></span>
          </span>
        </button>
        <button type="button" class="btn text" data-process="shaders" title="Translate and cache the game's shaders ahead of play">
          ${icons.shaders}<span>Prepare Shaders</span>
        </button>
        <button type="button" class="btn primary btn-launch" id="topbar-launch" data-action="topbar-launch">
          ${icons.play}<span>Play</span>
        </button>
      </footer>
    </div>`
}

async function main(): Promise<void> {
  mountShell()
  boot = await invoke<Bootstrap>('bootstrap')
  config = boot.config
  setLanguage(config.language)
  syncShellTranslations()
  definitions = new Map(boot.definitions.map(def => [def.key, def]))

  await Promise.all([
    listen<ProcessStatus>('process-status', ({ payload }) => {
      const wasActive = !!process?.active
      const wasKind = process?.kind
      const wasStopped = stopping
      process = payload
      if (process.active && !wasActive) {
        resetLiveMetrics(process.kind)
        updateLastSessionCard()
      }
      if (!process.active) {
        stopping = false
        telemetry.startedAt = null
        if (wasActive && wasKind === 'play') {
          if (config.launch.profileGpuPasses) {
            config.launch.profileGpuPasses = false
          }
          finalizePlaySession(process.failed, wasStopped, process.message)
          void refreshSaveProfiles()
          if (tab === 'Settings' && settingsTab === 'advanced') drawSettingsTabContent()
        }
        if (process.failed && process.message) {
          const refined = refineFailureNotice(process.message)
          setNotice(refined.text, true, refined.actions)
        } else {
          setNotice(process.message, process.failed)
        }
        if (process.kind === 'play') void refreshSettings()
      }
      updateChrome()
    }),
    listen<LogLine[]>('process-log', ({ payload }) => {
      const ts = formatTimestamp()
      const currentKind = process?.kind
      const stamped: StoredLogLine[] = payload.map(line => {
        ingestLogMetrics(line)
        const looksShader =
          currentKind === 'shaders' ||
          /^(?:PROGRESS |programs\s+\d+|containers\s+\d+|DXIL\s+|replaced\s+\d+)/i.test(line.text.trim())
        return {
          ...line,
          category: looksShader ? 'shaders' : 'game',
          timestamp: ts,
        }
      })
      logLines.push(...stamped)
      if (logLines.length > MAX_LOG_LINES) {
        logLines.splice(0, logLines.length - MAX_LOG_LINES)
      }
      updateConsoleFilterCounts()
      if (tab === 'System' && systemTab === 'console') appendConsoleLines(stamped)
    }),
    listen<RuntimeProgress>('runtime-progress', ({ payload }) => {
      runtimeProgress = payload
      updateTopbarLiveChip()
      if (tab === 'System' && systemTab === 'runtimes') drawRuntimeProgress()
    }),
    listen<UpdateProgress>('update-progress', ({ payload }) => {
      updateProgress = payload
      drawUpdateUi()
    }),
  ])

  document.documentElement.dataset.theme = 'allan'
  wireEvents()
  const globalSearch = el<HTMLInputElement>('global-search')
  globalSearch?.addEventListener('input', () => {
    search = globalSearch.value
    if (tab !== 'Settings' && search.trim().length > 0) {
      selectTab('Settings')
    } else if (tab === 'Settings') {
      drawSettingsTabContent()
    }
    const inlineSearch = el<HTMLInputElement>('setting-search')
    if (inlineSearch && inlineSearch.value !== search) {
      inlineSearch.value = search
    }
  })
  renderPane()
  void syncWindowMaxState()
  void applyUiScale()
  window.addEventListener('resize', () => {
    void syncWindowMaxState()
    void applyUiScale()
    if (popoverAnchor) positionInfoPopover(popoverAnchor)
  })

  if (boot.notice) {
    setNotice(boot.notice + '\n' + boot.configPath, true)
  }

  void refreshReady()
  void refreshSettings()
  void refreshSaveProfiles()
  void refreshBindings()
  if (config.paths.larpExe) {
    void refreshRuntimes(false)
  }
  drawUpdateUi()
  window.setTimeout(() => {
    void checkForUpdates(false)
  }, 1200)

  // First start: open PC Setup once so new users see the recommended fixes.
  let setupSeen = true
  try {
    setupSeen = localStorage.getItem('vodka.setupSeen') === '1'
    localStorage.setItem('vodka.setupSeen', '1')
  } catch {
    // No storage: skip the first-run jump.
  }
  if (!setupSeen) openSystemSubTab('setup')
  else void refreshSetup()

  void invoke<Hardware>('hardware_info')
    .then(result => {
      hardware = result
      if (tab === 'Play') {
        updateFactsBar()
        updateQuickGraphics()
      } else if (tab === 'Settings' && settingsTab === 'upscaling') {
        drawSettingsTabContent()
      }
      const meta = el('topbar-meta')
      if (meta && tab === 'Play') meta.textContent = getTopbarSubtitle()
    })
    .catch(error => setNotice(error, true))
}

void main().catch(error => setNotice(error, true))
