export type Values = Record<string, string>
export type Language =
  | 'en'
  | 'zh-CN'
  | 'zh-TW'
  | 'es'
  | 'pt-BR'
  | 'fr'
  | 'de'
  | 'ru'
  | 'it'
  | 'pl'
  | 'tr'
  | 'ko'
export type Tab = 'Play' | 'Settings' | 'Controls' | 'System' | 'FAQ'
export type UiMode = 'simple' | 'advanced'
export type ProcessKind = 'play' | 'shaders' | 'profile'
export type SettingsTab = 'graphics' | 'upscaling' | 'external_fg' | 'advanced'
export type ControlsTab = 'keybinds' | 'mods'
export type SystemTab = 'setup' | 'runtimes' | 'game' | 'console'
export type SprintMode = 'click' | 'hold' | 'tap' | 'holda'
export type PromptStyle = 'auto' | 'keys' | 'xbox' | 'playstation'
export type AutoCenterMode = 'auto' | 'off' | 'on'
export type LogFilter = 'all' | 'game' | 'shaders'

export interface Paths {
  gameDir: string
  larpExe: string
  dataDir: string
  cacheDir: string
  bindings: string
  shaderReplace: string
  loadingScreens: string
}

export interface CacheResolution {
  resolved: string
  discoveredSubfolder: boolean
  hasShaders: boolean
  hasPipelines: boolean
  summary: string
}

export interface LaunchOptions {
  console: string
  saveProfile: string
  resolution: string
  skipIntro: boolean
  streamBudget: number | null
  cardBudget: number | null
  keptMipsMb: number | null
  ultimateEdition: boolean
  viceCityPack: boolean
  dlssPreset: string
  dlssInt8: string
  rt: string
  mipBias: number | null
  subrenderWorkers: number
  lazyPipelines: boolean
  perfOverlay: boolean
  hidePipelineBanner: boolean
  autoMinimize: boolean
  gameLanguage: string
  ultrawide: boolean
  allowTearing: boolean
  vsync: boolean
  weatherFix: boolean
  dsTriggers: boolean
  dsTriggerStrength: string
  dsLightbar: string
  dsHaptics: boolean
  dstorageCacheGb: number | null
  useMfgUnlocker: boolean
  mfgUnlocker: string
  anrFrameGeneration: string
  xessFrameGeneration: string
  xessTarget30Fps: boolean
  mfgMenuKey: string
  vramGuard: string
  foliagePreset: string
  rtMaxDist: string
  rtFoliage: string
  rtSkipFar: boolean
  nativeRtGi: boolean
  cityGovernor: string
  maxAnisotropy: string
  igpuOffload: boolean
  rtBypass: string
  rtBypassGiIntensity: number
  rtBypassHdrClamp: number
  rrRtBlend: string
  skipRtBuild: boolean
  neuralDenoiser: boolean
  neuralRadianceCache: boolean
  vrsMode: string
  offloadColdL0: boolean
  prioritizeRam: boolean
  framePacing: string
  framePacingOffsetMs: number
  rtHalfRate: string
  downgradeFp16Rt: boolean
  asyncCompute: boolean
  scanRtgi: boolean
  profileGpuPasses: boolean
  modsEnabled: boolean
}

export interface Theme {
  preset: string
  colors: Values
}

export interface Config {
  paths: Paths
  launch: LaunchOptions
  theme: Theme
  language: Language
}

export interface Definition {
  key: string
  label: string
  description: string
  choices: string[]
  defaultDetail: string | null
  advanced: boolean
  launchOnly: boolean
}

export interface Bootstrap {
  appVersion: string
  config: Config
  configPath: string
  defaultLaunch: LaunchOptions
  definitions: Definition[]
  notice: string | null
}

export interface UpdateInfo {
  currentVersion: string
  latestVersion: string
  updateAvailable: boolean
  releaseName: string
  releaseUrl: string
  notes: string
  assetName?: string | null
  assetUrl: string | null
  assetSize: number | null
  checksumsUrl: string | null
  source?: string
  isHotfix?: boolean
  launcherUpdateFlag?: boolean
  remoteBuildId?: string | null
  highlights?: string[]
}

export interface UpdateProgress {
  stage: string
  message: string
  bytes: number
  total: number | null
}

export interface GpuInfo {
  name: string
  vramBytes: number
  sharedBytes: number
  vendor: string
  isIntegrated: boolean
}

export interface Hardware {
  gpu: string | null
  vramBytes: number | null
  logicalCores: number
  os: string
  cpuName?: string | null
  ramTotalBytes?: number
  ramAvailBytes?: number
  pagefileTotalBytes?: number
  gpus?: GpuInfo[]
  hasIgpu?: boolean
}

export interface ModEntry {
  fileName: string
  displayName: string
  kind: 'dll' | 'asi' | string
  enabled: boolean
  sizeBytes: number
}

export interface ModsInfo {
  dir: string
  exists: boolean
  hasVicehook: boolean
  mods: ModEntry[]
}

export interface ProcessStatus {
  kind: ProcessKind
  active: boolean
  message: string
  done: number | null
  total: number | null
  failed: boolean
}

export interface LogLine {
  source: string
  text: string
}

export interface StoredLogLine extends LogLine {
  category: 'game' | 'shaders'
  timestamp: string
}

export interface Package {
  id: string
  title: string
  detail: string
  folder: string
  status: 'Verified' | 'Installed' | 'Missing'
  missing: string[]
  mismatched: string[]
}

export interface RuntimeProgress {
  id: string
  message: string
  bytes: number
  total: number | null
}

export interface PathCheckState {
  state: 'ok' | 'missing' | 'optional' | 'error'
  detail: string
}

export interface ShaderStats {
  translated: number | null
  total: number | null
  cached: number | null
  pipelines: number | null
}

export interface LiveTelemetry {
  startedAt: number | null
  fps: number | null
  frameMs: number | null
  vramUsedMb: number | null
  vramBudgetMb: number | null
  hitches: number
}

export interface LastSessionStats {
  endedAt: number
  durationMs: number
  outcome: 'completed' | 'stopped' | 'crash'
  exitMessage: string | null
  avgFps: number | null
  low1Fps: number | null
  peakFps: number | null
  avgFrameMs: number | null
  avgCpuMs: number | null
  peakDraws: number | null
  peakVramMb: number | null
  vramBudgetMb: number | null
  hitches: number
  samples: number
  profile: string
  allanVersion: string
}

export interface ExportLogsResult {
  path: string
  filesIncluded: string[]
  sizeBytes: number
}

export interface SaveProfileSummary {
  id: string
  fileCount: number
  totalBytes: number
  newestUnix: number
  isActive: boolean
}

export interface ExportSaveResult {
  path: string
  profile: string
  fileCount: number
  totalBytes: number
  archiveBytes: number
}

export interface ImportSaveResult {
  profile: string
  fileCount: number
  totalBytes: number
  verifiedManifest: boolean
  sourceProfile: string | null
  sourceVersion: string | null
  activated: boolean
}

export interface Bindings {
  sensitivity: number
  nativeAim: boolean
  aimSensitivity: number
  invertY: boolean
  menuMouse: boolean
  prompts: PromptStyle
  keyboardDriving: boolean
  vehicleAutoCenter: AutoCenterMode
  nativeActions: boolean
  wheelWeaponSwitch: boolean
  sprintMode: SprintMode
  keys: Record<string, string[]>
}

export interface BindingsPayload {
  path: string
  exists: boolean
  bindings: Bindings
}

export interface SetupCheck {
  id: string
  title: string
  status: 'ok' | 'warn' | 'bad' | 'info'
  detail: string
  fix?: string | null
  admin: boolean
  reboot: boolean
}

export interface SaveSource {
  dataDir: string
  label: string
  slots: number
  newest: number
}
