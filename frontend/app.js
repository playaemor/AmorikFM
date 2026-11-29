'use strict';

function isTouchPrimaryDevice() {
  return Boolean(
    window.AmorikNative
    || (window.matchMedia && window.matchMedia('(hover: none), (pointer: coarse)').matches)
    || ((navigator.maxTouchPoints || 0) > 0 && /android|iphone|ipad|ipod|mobile/i.test(navigator.userAgent || ''))
  );
}

function syncTouchDeviceClass() {
  document.documentElement.classList.toggle('is-touch-device', isTouchPrimaryDevice());
}

function isSingleTapTrackEvent(pointerType) {
  if (isTouchPrimaryDevice()) return true;
  if (pointerType === 'touch' || pointerType === 'pen') return true;
  if (pointerType === 'mouse') return false;
  return false;
}

function isIosPlatform() {
  return Boolean(
    (typeof state !== 'undefined' && state.serverSettings && state.serverSettings.platform === 'ios')
    || (window.AmorikNative && window.AmorikNative.platform === 'ios')
  );
}

function useNativeIosAudio() {
  return Boolean(
    window.AmorikNative
    && window.AmorikNative.platform === 'ios'
    && typeof window.AmorikNative.nativePlayQueue === 'function'
  );
}

syncTouchDeviceClass();
if (window.matchMedia) {
  const mq = window.matchMedia('(hover: none), (pointer: coarse)');
  if (typeof mq.addEventListener === 'function') mq.addEventListener('change', syncTouchDeviceClass);
}

const THEMES = [
  { id: 'amorik', name: 'Amorik Teal', color: '#00e5a3' },
  { id: 'obsidian', name: 'Obsidian', color: '#3b82f6' },
  { id: 'amber', name: 'Amber Vinyl', color: '#f59e0b' },
  { id: 'crimson', name: 'Crimson', color: '#e11d48' },
  { id: 'violet', name: 'Royal Violet', color: '#a855f7' },
  { id: 'emerald', name: 'Emerald Night', color: '#1db954' },
  { id: 'cyber', name: 'Cyber Neon', color: '#ec4899' },
  { id: 'arctic', name: 'Arctic Light', color: '#0ea5e9' },
  { id: 'sunset', name: 'Sunset Peach', color: '#ff6b4a' },
  { id: 'sakura', name: 'Sakura Glow', color: '#f472b6' },
  { id: 'nord', name: 'Nordic Ice', color: '#38bdf8' },
  { id: 'gold', name: 'Gold Vinyl', color: '#eab308' },
  { id: 'custom', name: 'Своя тема', color: 'linear-gradient(135deg, #00e5a3, #3b82f6, #ec4899)' },
];

const SURFACE_STYLES = [
  { id: 'glass', name: 'Матовое стекло', desc: 'Полупрозрачность и размытие' },
  { id: 'matte', name: 'Матовый монолит', desc: 'Чёткие плотные карточки без стекла' },
  { id: 'oled', name: 'AMOLED Чёрный', desc: 'Глубокий чёрный для ночи и OLED' },
  { id: 'neon', name: 'Неоновое свечение', desc: 'Светящиеся акценты и контуры' },
  { id: 'retro', name: 'Ретро Винил', desc: 'Структурные рамки в стиле hi-fi' },
];

const FEED_CATEGORIES = [
  { id: 'for_you', label: 'Для тебя' },
  { id: 'trends', label: 'Чарты и хиты' },
  { id: 'new_releases', label: 'Новые релизы' },
  { id: 'rus', label: 'Русская волна' },
  { id: 'rus_rap', label: 'Русский рэп' },
  { id: 'hiphop', label: 'Hip-Hop & Trap' },
  { id: 'rock', label: 'Рок' },
  { id: 'indie', label: 'Инди' },
  { id: 'pop', label: 'Поп-музыка' },
  { id: 'electronic', label: 'Электроника' },
  { id: 'phonk', label: 'Фонк и драйв' },
  { id: 'metal', label: 'Метал' },
  { id: 'rnb', label: 'R&B и соул' },
  { id: 'jazz', label: 'Джаз и фанк' },
  { id: 'anime', label: 'Аниме и игры' },
  { id: 'lofi', label: 'Lo-Fi' },
];

const state = {
  prefs: {
    theme: localStorage.getItem('amorik_theme') || 'amorik',
    surfaceStyle: localStorage.getItem('amorik_surface_style') || 'glass',
    customColors: loadStoredCustomColors(),
    videoBgMode: localStorage.getItem('amorik_video_bg') || 'auto',
    glassBlur: localStorage.getItem('amorik_glass_blur') !== '0',
    perfMode: localStorage.getItem('amorik_perf_mode') === '1',
    autoDownload: localStorage.getItem('amorik_auto_dl') === '1',
    autoDownloadVideo: localStorage.getItem('amorik_auto_dl_video') === '1',
    dataSaver: localStorage.getItem('amorik_data_saver') === '1',
    loudnessNorm: localStorage.getItem('amorik_loudness_norm') !== '0',
  },
  customBgUrl: null,
  serverSettings: null,
  playlists: [],
  activeView: 'playlist', // 'playlist' | 'playlists' | 'albums' | 'feed' | 'discover' | 'import' | 'liked' | 'all' | 'lyrics'
  activePlaylistId: null,
  activePlaylist: null,
  tracksList: [],
  playlistRecs: {},
  filterQuery: '',
  sortModes: loadStoredSortModes(),
  navHistory: [],
  lyricsReturnView: null,
  queueDrawerOpen: false,
  latestUpdateInfo: null,
  lyrics: {
    mobileOpen: false,
    editMode: false,
    key: null,
    data: null,
    loading: false,
    error: null,
    parsedLines: [],
    activeLineIdx: -1,
    syncOffsetSec: 0,
  },
  batchJob: null,
  batchPollTimer: null,
  importJob: null,
  importPollTimer: null,
  importForm: {
    url: '',
    playlistId: '',
    newName: '',
    text: '',
    textPlaylistName: '',
  },
  viewScrolls: {},
  filterQueries: {},
  downloadingIds: new Set(),
  feed: {
    category: 'for_you',
    platform: 'all',
    items: [],
    page: 0,
    loading: false,
    hasMore: true,
    addedKeys: new Set(),
    addingKeys: new Set(),
  },
  search: {
    mode: 'tracks',
    query: '',
    platform: 'all',
    items: [],
    albums: [],
    page: 0,
    loading: false,
    hasMore: false,
    addedKeys: new Set(),
    addingKeys: new Set(),
  },
  player: {
    queue: [],
    order: [],
    cursor: -1,
    currentTrack: null,
    playing: false,
    sourceView: null,
    sourcePlaylistId: null,
    shuffle: false,
    repeat: 'off', // 'off' | 'all' | 'one'
    wantPlaying: false,
    nativeCurrentTime: 0,
    nativeDuration: 0,
    nativeSyncPerfMs: 0,
    nativeBuffering: false,
    _nativeWinStart: 0,
    _nativeWinEnd: 0,
    _videoBgTimer: null,
    _prepareTimer: null,
    _lastPreparedKey: null,
    volume: loadStoredVolume(),
    lastVolume: 0.85,
    muted: false,
    seeking: false,
    hasVideoBg: false,
    videoTrackId: null,
    videoReqSeq: 0,
  },
  contextTrack: null,
  dragTrackId: null,
  uploadTargetPlaylistId: null,
  coverTargetPlaylistId: null,
  feedObserver: null,
  trackTableObserver: null,
};

const els = {};

function loadStoredVolume() {
  let v = parseFloat(localStorage.getItem('amorik_volume') || '0.85');
  if (!Number.isFinite(v)) return 0.85;
  if (v > 1) v = v / 100;
  return Math.max(0, Math.min(1, v));
}

function loadStoredSortModes() {
  try {
    const raw = localStorage.getItem('amorik_sort_modes');
    if (raw) {
      const p = JSON.parse(raw);
      if (p && typeof p === 'object') return p;
    }
  } catch {}
  return {};
}

function loadStoredCustomColors() {
  try {
    const raw = localStorage.getItem('amorik_custom_colors');
    if (raw) {
      const p = JSON.parse(raw);
      return {
        accent: p.accent || '#00e5a3',
        bg_base: p.bg_base || '#0e1218',
        bg_elevated: p.bg_elevated || '#161c26',
        text_primary: p.text_primary || '#f3f6fb',
      };
    }
  } catch {}
  return {
    accent: '#00e5a3',
    bg_base: '#0e1218',
    bg_elevated: '#161c26',
    text_primary: '#f3f6fb',
  };
}

function $(id) {
  return document.getElementById(id);
}

function initEls() {
  const ids = [
    'bgCustomImg', 'bgVideo', 'navHomeBtn', 'navFeedBtn', 'navDiscoverBtn', 'navAlbumsBtn',
    'navImportBtn', 'navLikedBtn', 'navAllBtn', 'uploadLocalBtn', 'createPlaylistBtn',
    'playlistSidebarList', 'globalFilterInput', 'clearGlobalSearchBtn',
    'perfModeBtn', 'settingsBtn', 'openShareCodeBtn', 'transferBtn', 'transferBtnLabel',
    'quickAddMediaBtn', 'globalJobDock', 'viewContent',
    'queueDrawer', 'closeQueueBtn', 'clearQueueBtn', 'queueNowPlaying',
    'queueList', 'playerNowTap', 'playerCover', 'playerCoverFallback',
    'playerTitle', 'playerArtist', 'playerSourceTag', 'playerLikeBtn', 'playerAddPlBtn',
    'shuffleBtn', 'prevBtn', 'playPauseBtn', 'playIcon', 'pauseIcon',
    'playerSpinner', 'nextBtn', 'repeatBtn', 'repeatOneBadge',
    'currentTimeLabel', 'seekSlider', 'durationLabel', 'lyricsToggleBtn', 'mobileBarLyricsBtn', 'videoBgQuickBtn',
    'queueToggleBtn', 'muteBtn', 'volIconHigh', 'volIconMute', 'volumeSlider',
    'mobilePlayerSheet', 'closeMobileSheetBtn', 'mobileSheetLyricsBtn',
    'mobileSheetLikeBtn', 'mobileSheetAddPlBtn', 'mobileSheetCoverWrap',
    'mobileSheetCover', 'mobileLyricsPanel', 'mobileSheetTitle', 'mobileSheetArtist',
    'mobileSeekSlider', 'mobileCurTime', 'mobileDurTime', 'mShuffleBtn',
    'mPrevBtn', 'mPlayBtn', 'mNextBtn', 'mRepeatBtn', 'mRepeatOneBadge', 'localAudioFileInput',
    'playlistCoverInput', 'customBgInput', 'profileFileInput', 'qrImageFileInput', 'modalBackdrop',
    'modalDialog', 'contextMenu', 'toastStack', 'audioPlayer',
  ];
  for (const id of ids) {
    els[id] = $(id);
  }
}

// =========================================================================
// Utilities
// =========================================================================

function esc(str) {
  if (str === null || str === undefined) return '';
  return String(str)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

function fmtTime(sec) {
  if (!Number.isFinite(sec) || sec < 0) return '0:00';
  const s = Math.floor(sec);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const rem = s % 60;
  if (h > 0) return `${h}:${String(m).padStart(2, '0')}:${String(rem).padStart(2, '0')}`;
  return `${m}:${String(rem).padStart(2, '0')}`;
}

function fmtMs(ms) {
  if (!ms || ms <= 0) return '0:00';
  return fmtTime(ms / 1000);
}

function fmtTotalDuration(ms) {
  const sec = Math.max(0, Math.floor((ms || 0) / 1000));
  const h = Math.floor(sec / 3600);
  const m = Math.floor((sec % 3600) / 60);
  if (h > 0) return `${h} ч ${m} мин`;
  return `${m} мин`;
}

function pluralTracks(n) {
  const mod10 = n % 10;
  const mod100 = n % 100;
  if (mod10 === 1 && mod100 !== 11) return `${n} трек`;
  if (mod10 >= 2 && mod10 <= 4 && (mod100 < 12 || mod100 > 14)) return `${n} трека`;
  return `${n} треков`;
}

function hexToRgb(hex) {
  const clean = String(hex || '').replace('#', '').trim();
  const full = clean.length === 3
    ? clean.split('').map((c) => c + c).join('')
    : clean.padEnd(6, '0').slice(0, 6);
  const num = parseInt(full, 16);
  if (Number.isNaN(num)) return { r: 16, g: 22, b: 32 };
  return { r: (num >> 16) & 255, g: (num >> 8) & 255, b: num & 255 };
}

function luminance(hex) {
  const { r, g, b } = hexToRgb(hex);
  return (0.299 * r + 0.587 * g + 0.114 * b) / 255;
}

function adjustHex(hex, delta) {
  const { r, g, b } = hexToRgb(hex);
  const clamp = (v) => Math.max(0, Math.min(255, v + delta));
  return `#${[clamp(r), clamp(g), clamp(b)].map((v) => v.toString(16).padStart(2, '0')).join('')}`;
}

function sourceBadge(src) {
  const s = String(src || '').toLowerCase();
  if (s === 'youtube') return '<span class="badge badge-yt">YouTube</span>';
  if (s === 'soundcloud') return '<span class="badge badge-sc">SoundCloud</span>';
  if (s === 'spotify_seed' || s === 'spotify_import') return '<span class="badge badge-sp">Spotify</span>';
  if (s === 'yandex_import' || s === 'yandex') return '<span class="badge badge-ym">Яндекс</span>';
  if (s === 'bandcamp') return '<span class="badge badge-bc">Bandcamp</span>';
  if (s === 'vk' || s === 'tiktok' || s === 'vimeo' || s === 'mixcloud' || s === 'web') {
    const lbl = s === 'web' ? 'Ссылка' : s.toUpperCase();
    return `<span class="badge badge-web">${lbl}</span>`;
  }
  return '<span class="badge badge-local">Файл</span>';
}

function sourceLabel(src) {
  const s = String(src || '').toLowerCase();
  if (s === 'youtube') return 'YouTube';
  if (s === 'soundcloud') return 'SoundCloud';
  if (s === 'spotify_seed' || s === 'spotify_import') return 'Spotify';
  if (s === 'yandex_import' || s === 'yandex') return 'Яндекс Музыка';
  if (s === 'bandcamp') return 'Bandcamp';
  if (s === 'vk' || s === 'tiktok' || s === 'vimeo' || s === 'mixcloud') return s.toUpperCase();
  if (s === 'web') return 'Ссылка';
  return 'Файл';
}

function coverSrc(track) {
  if (!track) return '';
  if (track.cover_url) {
    if (track.cover_url.startsWith('/api/') || track.cover_url.startsWith('http')) {
      return track.cover_url;
    }
    return track.cover_url;
  }
  if (track.cover_remote_url) {
    return `/api/media/cover-proxy?url=${encodeURIComponent(track.cover_remote_url)}`;
  }
  return '';
}

function extThumbSrc(url) {
  if (!url) return '';
  if (url.startsWith('/api/')) return url;
  return `/api/media/cover-proxy?url=${encodeURIComponent(url)}`;
}

function entryKey(item) {
  return `${item.platform || 'yt'}:${item.source_id || item.source_url || item.title}`;
}

function toast(msg, kind = 'ok') {
  const el = document.createElement('div');
  el.className = `toast ${kind}`;
  el.textContent = msg;
  els.toastStack.appendChild(el);
  setTimeout(() => {
    el.style.opacity = '0';
    el.style.transition = 'opacity 0.25s';
    setTimeout(() => el.remove(), 260);
  }, 3400);
}

async function api(url, opts = {}) {
  const init = {
    method: opts.method || 'GET',
    cache: 'no-store',
    headers: { ...(opts.headers || {}) },
  };
  if (opts.body !== undefined) {
    if (opts.body instanceof FormData) {
      init.body = opts.body;
    } else {
      init.headers['Content-Type'] = 'application/json';
      init.body = JSON.stringify(opts.body);
    }
  }
  const resp = await fetch(url, init);
  const ct = resp.headers.get('content-type') || '';
  const data = ct.includes('application/json') ? await resp.json() : await resp.text();
  if (!resp.ok) {
    const errMsg = (data && (data.detail || data.error)) || (typeof data === 'string' && data) || `Ошибка ${resp.status}`;
    throw new Error(errMsg);
  }
  return data;
}

// =========================================================================
// Themes, Custom Colors, Custom Background, Performance Mode
// =========================================================================

const CUSTOM_CSS_VARS = [
  '--accent', '--accent-hover', '--accent-fg', '--bg-black', '--bg-base',
  '--bg-elevated', '--bg-hover', '--bg-active', '--bg-glass-panel',
  '--bg-glass-bar', '--text-primary', '--text-secondary', '--border-subtle', '--hero-color',
];

function applyCustomThemeVars(enable) {
  const rootStyle = document.documentElement.style;
  if (!enable) {
    for (const v of CUSTOM_CSS_VARS) rootStyle.removeProperty(v);
    return;
  }
  const c = state.prefs.customColors || loadStoredCustomColors();
  const isLight = luminance(c.bg_base) > 0.55;
  const baseRgb = hexToRgb(c.bg_base);
  const elevRgb = hexToRgb(c.bg_elevated);
  const step = isLight ? -14 : 14;

  rootStyle.setProperty('--accent', c.accent);
  rootStyle.setProperty('--accent-hover', adjustHex(c.accent, isLight ? -18 : 22));
  rootStyle.setProperty('--accent-fg', luminance(c.accent) > 0.62 ? '#0a0e14' : '#ffffff');
  rootStyle.setProperty('--bg-black', adjustHex(c.bg_base, isLight ? -12 : -8));
  rootStyle.setProperty('--bg-base', c.bg_base);
  rootStyle.setProperty('--bg-elevated', c.bg_elevated);
  rootStyle.setProperty('--bg-hover', adjustHex(c.bg_elevated, step));
  rootStyle.setProperty('--bg-active', adjustHex(c.bg_elevated, step * 2));
  rootStyle.setProperty('--bg-glass-panel', `rgba(${baseRgb.r}, ${baseRgb.g}, ${baseRgb.b}, 0.36)`);
  rootStyle.setProperty('--bg-glass-bar', `rgba(${elevRgb.r}, ${elevRgb.g}, ${elevRgb.b}, 0.48)`);
  rootStyle.setProperty('--text-primary', c.text_primary);
  rootStyle.setProperty('--text-secondary', isLight ? '#475569' : '#aeb8c9');
  rootStyle.setProperty('--border-subtle', isLight ? 'rgba(15, 23, 42, 0.14)' : 'rgba(255, 255, 255, 0.12)');
  rootStyle.setProperty('--hero-color', c.bg_elevated);
}

function applyVisualPrefs() {
  const theme = state.prefs.theme || 'amorik';
  const surface = ['glass', 'matte', 'oled', 'neon', 'retro'].includes(state.prefs.surfaceStyle)
    ? state.prefs.surfaceStyle
    : 'glass';
  state.prefs.surfaceStyle = surface;

  document.documentElement.setAttribute('data-theme', theme === 'custom' ? 'amorik' : theme);
  applyCustomThemeVars(theme === 'custom');

  const perf = !!state.prefs.perfMode;
  const glass = !!state.prefs.glassBlur && (surface === 'glass' || surface === 'neon');
  const hasCustomBg = !!state.customBgUrl;
  const hasVideo = !!state.player.hasVideoBg && !perf && state.prefs.videoBgMode !== 'off';
  const hasBackdrop = hasCustomBg || hasVideo;

  ['surface-glass', 'surface-matte', 'surface-oled', 'surface-neon', 'surface-retro'].forEach((cls) => {
    document.body.classList.toggle(cls, cls === `surface-${surface}`);
  });
  document.body.classList.toggle('perf-mode', perf);
  document.body.classList.toggle('glass-enabled', glass);
  document.body.classList.toggle('has-custom-bg', hasCustomBg);
  document.body.classList.toggle('has-video-bg', hasVideo);
  document.body.classList.toggle('has-backdrop', hasBackdrop);

  if (els.bgCustomImg) {
    if (hasCustomBg) {
      if (els.bgCustomImg.getAttribute('data-url') !== state.customBgUrl) {
        els.bgCustomImg.src = state.customBgUrl;
        els.bgCustomImg.setAttribute('data-url', state.customBgUrl);
      }
      els.bgCustomImg.classList.remove('hidden');
    } else {
      els.bgCustomImg.classList.add('hidden');
      els.bgCustomImg.removeAttribute('src');
      els.bgCustomImg.removeAttribute('data-url');
    }
  }

  if (els.perfModeBtn) {
    els.perfModeBtn.classList.toggle('active-accent', perf);
    els.perfModeBtn.setAttribute('aria-pressed', String(perf));
  }

  localStorage.setItem('amorik_theme', theme);
  localStorage.setItem('amorik_surface_style', surface);
  localStorage.setItem('amorik_custom_colors', JSON.stringify(state.prefs.customColors));
  localStorage.setItem('amorik_video_bg', state.prefs.videoBgMode);
  localStorage.setItem('amorik_glass_blur', state.prefs.glassBlur ? '1' : '0');
  localStorage.setItem('amorik_perf_mode', perf ? '1' : '0');
  localStorage.setItem('amorik_auto_dl', state.prefs.autoDownload ? '1' : '0');
  localStorage.setItem('amorik_auto_dl_video', state.prefs.autoDownloadVideo ? '1' : '0');
  localStorage.setItem('amorik_data_saver', state.prefs.dataSaver ? '1' : '0');
  localStorage.setItem('amorik_loudness_norm', state.prefs.loudnessNorm ? '1' : '0');

  updateVideoQuickButton();
}

function updateVideoQuickButton() {
  const btn = els.videoBgQuickBtn;
  if (!btn) return;
  const tr = state.player.currentTrack;
  if (!tr || (tr.source_type === 'local' && !tr.video_file && !state.player.hasVideoBg)) {
    btn.classList.add('hidden');
    return;
  }
  btn.classList.remove('hidden');
  const active = state.player.hasVideoBg && state.prefs.videoBgMode !== 'off' && !state.prefs.perfMode;
  btn.classList.toggle('active-accent', active);
}

async function saveServerSettings(patch) {
  try {
    const s = await api('/api/settings', { method: 'PUT', body: patch });
    applySettingsPayload(s);
    return s;
  } catch (err) {
    toast(err.message || 'Не удалось сохранить настройки', 'err');
    return null;
  }
}

function applySettingsPayload(s) {
  if (!s) return;
  state.serverSettings = s;
  if (typeof s.auto_download === 'boolean') state.prefs.autoDownload = s.auto_download;
  if (typeof s.auto_download_video === 'boolean') state.prefs.autoDownloadVideo = s.auto_download_video;
  if (typeof s.data_saver === 'boolean') state.prefs.dataSaver = s.data_saver;
  if (s.video_bg_mode) state.prefs.videoBgMode = s.video_bg_mode;
  if (typeof s.glass_blur === 'boolean') state.prefs.glassBlur = s.glass_blur;
  if (typeof s.perf_mode === 'boolean') state.prefs.perfMode = s.perf_mode;
  if (s.theme) state.prefs.theme = s.theme;
  if (s.surface_style) state.prefs.surfaceStyle = s.surface_style;
  if (typeof s.loudness_normalization === 'boolean') state.prefs.loudnessNorm = s.loudness_normalization;
  if (s.custom_colors) state.prefs.customColors = s.custom_colors;
  state.customBgUrl = s.custom_bg_url || null;
  applyVisualPrefs();
  applyTrackLoudnessGain(state.player.currentTrack);
}

// =========================================================================
// Constant Volume Engine (Web Audio Leveler + Native Loudness Gain)
// =========================================================================

const loudnessAudio = {
  ctx: null,
  source: null,
  preGain: null,
  comp: null,
  initFailed: false,
};

function ensureWebAudioLoudnessGraph() {
  if (useNativeIosAudio() || loudnessAudio.initFailed || loudnessAudio.ctx) return loudnessAudio.ctx;
  const AudioCtx = window.AudioContext || window.webkitAudioContext;
  if (!AudioCtx || !els.audioPlayer) return null;
  try {
    const ctx = new AudioCtx();
    const source = ctx.createMediaElementSource(els.audioPlayer);
    const preGain = ctx.createGain();
    const comp = ctx.createDynamicsCompressor();
    comp.threshold.value = -19;
    comp.knee.value = 14;
    comp.ratio.value = 3.2;
    comp.attack.value = 0.012;
    comp.release.value = 0.24;
    source.connect(preGain);
    preGain.connect(comp);
    comp.connect(ctx.destination);
    loudnessAudio.ctx = ctx;
    loudnessAudio.source = source;
    loudnessAudio.preGain = preGain;
    loudnessAudio.comp = comp;
    return ctx;
  } catch {
    loudnessAudio.initFailed = true;
    return null;
  }
}

function applyTrackLoudnessGain(tr) {
  const enabled = state.prefs.loudnessNorm !== false;
  if (useNativeIosAudio()) {
    try {
      window.AmorikNative.nativeCommand('setLoudnessNorm', enabled ? 1 : 0);
    } catch {}
    return;
  }
  const rawGain = (tr && Number.isFinite(Number(tr.loudness_gain)) && Number(tr.loudness_gain) > 0.1)
    ? Number(tr.loudness_gain)
    : 1.0;
  const targetGain = enabled ? Math.max(0.25, Math.min(1.85, rawGain)) : 1.0;
  if (loudnessAudio.ctx && loudnessAudio.preGain && loudnessAudio.comp) {
    const now = loudnessAudio.ctx.currentTime;
    try {
      loudnessAudio.preGain.gain.setTargetAtTime(targetGain, now, 0.08);
      loudnessAudio.comp.ratio.setTargetAtTime(enabled ? 3.2 : 1.0, now, 0.08);
      loudnessAudio.comp.threshold.setTargetAtTime(enabled ? -19 : 0, now, 0.08);
    } catch {}
  }
  if (tr && tr.id && !tr.isExternal && tr.loudness_db == null && !tr._loudnessFetched) {
    tr._loudnessFetched = true;
    api(`/api/tracks/${tr.id}/loudness`)
      .then((res) => {
        if (res && Number.isFinite(Number(res.loudness_gain))) {
          tr.loudness_gain = Number(res.loudness_gain);
          if (state.player.currentTrack === tr) applyTrackLoudnessGain(tr);
        }
      })
      .catch(() => {});
  }
}

// =========================================================================
// Portable JSON Profile Transfer (Export / Import between devices)
// =========================================================================

const transferOpts = {
  mode: 'merge',
  applyTheme: true,
};

async function importProfilePayload(snapshotObj, mode, applyTheme) {
  const res = await api('/api/profile/import', {
    method: 'POST',
    body: {
      mode,
      apply_theme: applyTheme,
      snapshot: snapshotObj,
    },
  });
  if (applyTheme) {
    try {
      const freshSettings = await api('/api/settings');
      applySettingsPayload(freshSettings);
    } catch {}
  }
  await loadPlaylists();
  state.activePlaylistId = null;
  await switchView('playlist');
  closeModal();
  toast(
    `Перенесено: ${res.added_playlists || 0} плейлистов, ${res.added_tracks || 0} треков`,
    'ok'
  );
}

async function copyTextSafe(text) {
  if (navigator.clipboard && navigator.clipboard.writeText) {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {}
  }
  const ta = document.createElement('textarea');
  ta.value = text;
  ta.style.position = 'fixed';
  ta.style.opacity = '0';
  document.body.appendChild(ta);
  ta.select();
  const ok = document.execCommand('copy');
  ta.remove();
  return ok;
}

function openTransferModal() {
  showModal(`
    <div class="modal-title">Перенос медиатеки</div>

    <div class="glass-card" style="padding:16px;margin-bottom:14px">
      <div style="font-size:14px;font-weight:700;margin-bottom:8px">Выгрузить</div>
      <label style="display:flex;align-items:center;gap:8px;font-size:13px;color:var(--text-secondary);margin-bottom:12px;cursor:pointer">
        <input type="checkbox" id="trExportTheme" checked />
        <span>Включить тему и цвета</span>
      </label>
      <div style="display:flex;gap:8px;flex-wrap:wrap">
        <button class="pill-cta" id="trDownloadJsonBtn">Скачать файл JSON</button>
        <button class="pill-secondary" id="trCopyJsonBtn">Копировать текст</button>
      </div>
    </div>

    <div class="glass-card" style="padding:16px">
      <div style="font-size:14px;font-weight:700;margin-bottom:10px">Загрузить</div>
      <div class="modal-field" style="margin-bottom:10px">
        <label>Режим переноса</label>
        <select class="select-input" id="trImportMode">
          <option value="merge">Добавить и объединить с текущими</option>
          <option value="replace">Заменить текущую медиатеку целиком</option>
        </select>
      </div>
      <label style="display:flex;align-items:center;gap:8px;font-size:13px;color:var(--text-secondary);margin-bottom:12px;cursor:pointer">
        <input type="checkbox" id="trApplyTheme" checked />
        <span>Применить оформление из профиля</span>
      </label>
      <div style="display:flex;gap:8px;flex-wrap:wrap;margin-bottom:12px">
        <button class="pill-cta" id="trPickFileBtn">Выбрать файл JSON</button>
      </div>
      <details style="font-size:12.5px;color:var(--text-secondary)">
        <summary style="cursor:pointer;font-weight:600">Или вставить скопированный текст JSON</summary>
        <textarea class="textarea-input" id="trPasteArea" style="margin-top:8px;min-height:86px" placeholder='{"app":"AmorikFM","playlists":[...]}'></textarea>
        <div style="margin-top:8px;text-align:right">
          <button class="pill-secondary" id="trImportTextBtn">Импортировать текст</button>
        </div>
      </details>
    </div>

    <div class="modal-actions">
      <button class="pill-secondary" id="trCloseBtn">Закрыть</button>
    </div>
  `);

  $('trCloseBtn').onclick = closeModal;
  $('trDownloadJsonBtn').onclick = () => {
    const inc = $('trExportTheme').checked ? 'true' : 'false';
    const a = document.createElement('a');
    a.href = `/api/profile/export?include_theme=${inc}`;
    a.download = `amorikfm-profile-${new Date().toISOString().slice(0, 10)}.json`;
    document.body.appendChild(a);
    a.click();
    a.remove();
    toast('Профиль выгружается в файл (.json)', 'ok');
  };

  $('trCopyJsonBtn').onclick = async () => {
    try {
      const inc = $('trExportTheme').checked ? 'true' : 'false';
      const snap = await api(`/api/profile/export?include_theme=${inc}`);
      const copied = await copyTextSafe(JSON.stringify(snap));
      toast(copied ? 'Профиль скопирован в буфер обмена' : 'Не удалось скопировать в буфер', copied ? 'ok' : 'err');
    } catch (err) {
      toast(err.message, 'err');
    }
  };

  $('trPickFileBtn').onclick = () => {
    transferOpts.mode = $('trImportMode').value;
    transferOpts.applyTheme = $('trApplyTheme').checked;
    els.profileFileInput.click();
  };

  $('trImportTextBtn').onclick = async () => {
    const raw = $('trPasteArea').value.trim();
    if (!raw) return toast('Вставьте текст профиля JSON', 'err');
    try {
      const parsed = JSON.parse(raw);
      await importProfilePayload(
        parsed,
        $('trImportMode').value,
        $('trApplyTheme').checked
      );
    } catch (err) {
      toast(err.message || 'Некорректный формат JSON', 'err');
    }
  };
}

// =========================================================================
// Audio & Instant Video Background Player + Native Android Bridge
// =========================================================================

let lastNativeSyncMs = 0;

function getAudioCurrentTime() {
  if (useNativeIosAudio()) {
    let base = Number(state.player.nativeCurrentTime || 0);
    if (state.player.playing && !state.player.nativeBuffering && state.player.nativeSyncPerfMs > 0) {
      const nowMs = (typeof performance !== 'undefined' && performance.now) ? performance.now() : Date.now();
      const elapsed = Math.max(0, (nowMs - state.player.nativeSyncPerfMs) / 1000);
      base += Math.min(elapsed, 0.3);
    }
    return base;
  }
  const a = els.audioPlayer;
  return (a && Number.isFinite(a.currentTime)) ? a.currentTime : 0;
}

function getAudioDuration() {
  if (useNativeIosAudio()) {
    const nd = Number(state.player.nativeDuration || 0);
    if (Number.isFinite(nd) && nd > 0) return nd;
  } else {
    const a = els.audioPlayer;
    if (a && Number.isFinite(a.duration) && a.duration > 0) return a.duration;
  }
  const tr = state.player.currentTrack;
  return ((tr && tr.duration_ms) || 0) / 1000;
}

function setAudioSeekSec(targetSec) {
  const safe = Math.max(0, Number.isFinite(targetSec) ? targetSec : 0);
  if (useNativeIosAudio()) {
    state.player.nativeCurrentTime = safe;
    state.player.nativeSyncPerfMs = (typeof performance !== 'undefined' && performance.now) ? performance.now() : Date.now();
    try {
      window.AmorikNative.nativeCommand('seek', Math.round(safe * 1000));
    } catch {}
    return;
  }
  try {
    if (els.audioPlayer) els.audioPlayer.currentTime = safe;
  } catch {}
}

function buildNativeIosTrackItem(tr, gIdx) {
  if (!tr) return null;
  let iosMediaUrl = '';
  let fallbackStreamUrl = '';
  if (!tr.isExternal && tr.id) {
    iosMediaUrl = `/api/tracks/${tr.id}/ios-media`;
    fallbackStreamUrl = tr.stream_url || `/api/tracks/${tr.id}/stream`;
  } else {
    const su = tr.source_url || '';
    const title = tr.title || '';
    const artist = tr.artist || '';
    iosMediaUrl = `/api/media/ios-media-external?url=${encodeURIComponent(su)}&title=${encodeURIComponent(title)}&artist=${encodeURIComponent(artist)}`;
    fallbackStreamUrl = tr.stream_url || `/api/media/stream-external?url=${encodeURIComponent(su)}&title=${encodeURIComponent(title)}&artist=${encodeURIComponent(artist)}`;
  }
  return {
    id: (!tr.isExternal && tr.id) ? tr.id : null,
    g_idx: gIdx,
    title: tr.title || 'AmorikFM',
    artist: tr.artist || '',
    duration_ms: tr.duration_ms || 0,
    cover_url: coverSrc(tr) || '',
    ios_media_url: iosMediaUrl,
    stream_url: fallbackStreamUrl,
    source_url: tr.source_url || '',
    is_liked: !!tr.is_liked,
    loudness_gain: Number(tr.loudness_gain || 1.0),
  };
}

function buildNativeQueuePayload(extra = {}) {
  const order = state.player.order || [];
  const cursor = Math.max(0, state.player.cursor);
  const start = order.length <= 500 ? 0 : Math.max(0, cursor - 40);
  const end = order.length <= 500 ? order.length : Math.min(order.length, cursor + 220);
  state.player._nativeWinStart = start;
  state.player._nativeWinEnd = end;
  const tracks = [];
  for (let i = start; i < end; i++) {
    const tr = state.player.queue[order[i]];
    const item = buildNativeIosTrackItem(tr, i);
    if (item) tracks.push(item);
  }
  const plId = state.player.sourcePlaylistId;
  const cachedRec = plId ? state.playlistRecs[plId] : null;
  const fallbackRecs = (cachedRec && Array.isArray(cachedRec.items))
    ? cachedRec.items
        .filter((x) => !!x.source_url)
        .slice(0, 12)
        .map((x) => buildNativeIosTrackItem(extEntryToPlayerTrack(x), -1))
        .filter(Boolean)
    : [];
  const winCursor = Math.max(0, Math.min(tracks.length - 1, cursor - start));
  return {
    tracks,
    cursor: tracks.length ? winCursor : -1,
    repeat: state.player.repeat || 'off',
    shuffle: !!state.player.shuffle,
    loudness_norm: state.prefs.loudnessNorm !== false,
    playlist_id: state.player.sourcePlaylistId ?? null,
    fallback_recs: fallbackRecs,
    ...extra,
  };
}

function syncNativeIosQueue(clearPreload = false) {
  if (!useNativeIosAudio()) return;
  if (!state.player.order.length || state.player.cursor < 0) return;
  try {
    const payload = buildNativeQueuePayload({ clear_preload: !!clearPreload });
    window.AmorikNative.nativeSyncQueue(JSON.stringify(payload));
  } catch {}
}

function serializePlayerSnapshot() {
  const tr = state.player.currentTrack;
  if (!tr) return null;
  const a = els.audioPlayer;
  const durSec = getAudioDuration();
  const curSec = getAudioCurrentTime();
  const isPlaying = useNativeIosAudio() ? !!state.player.playing : !!(a && !a.paused);
  const cov = coverSrc(tr) || '';
  const curIdx = Math.max(0, state.player.cursor);
  const winStart = Math.max(0, curIdx - 20);
  const upIndices = state.player.order.slice(winStart, curIdx + 150);
  const winQueue = upIndices.map((idx) => state.player.queue[idx]).filter(Boolean);
  const winOrder = winQueue.map((_, i) => i);
  const winCursor = Math.min(curIdx - winStart, Math.max(0, winQueue.length - 1));
  return {
    title: tr.title || 'AmorikFM',
    artist: tr.artist || 'AmorikFM',
    cover_url: cov,
    base_url: location.origin,
    is_playing: isPlaying,
    is_liked: !!tr.is_liked,
    shuffle: !!state.player.shuffle,
    position_ms: Math.round(curSec * 1000),
    duration_ms: Math.round(durSec * 1000),
    full_state: {
      track: tr,
      queue: winQueue,
      order: winOrder,
      cursor: winCursor,
      playing: isPlaying,
      source_view: state.player.sourceView || null,
      source_playlist_id: state.player.sourcePlaylistId ?? null,
      shuffle: !!state.player.shuffle,
      repeat: state.player.repeat || 'off',
      position_ms: Math.round(curSec * 1000),
      duration_ms: Math.round(durSec * 1000),
      updated_at: Date.now(),
    },
  };
}

const listenTracker = {
  trackId: null,
  accMs: 0,
  lastTickMs: 0,
};

function fmtListenDuration(ms) {
  const sec = Math.max(0, Math.round((Number(ms) || 0) / 1000));
  const min = Math.floor(sec / 60);
  const h = Math.floor(min / 60);
  const remM = min % 60;
  if (h > 0) return `${h} ч ${remM} мин`;
  if (min > 0) return `${min} мин`;
  if (sec > 0) return `${sec} сек`;
  return '0 мин';
}

function flushListenMs(force = false) {
  const tid = listenTracker.trackId;
  const ms = Math.round(listenTracker.accMs || 0);
  if (!tid || ms < (force ? 500 : 8000)) return;
  listenTracker.accMs = 0;
  try {
    fetch(`/api/tracks/${tid}/listen`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ ms }),
      keepalive: true,
    })
      .then((r) => (r.ok ? r.json() : null))
      .then((fresh) => {
        if (fresh && fresh.id) applyRefreshedTrackMeta(fresh);
      })
      .catch(() => {});
  } catch {}
}

let lastTaskbarStateKey = '';

function pushNativeAndStoreState(force = false) {
  if (Date.now() < (state.player.suppressNativeSyncUntil || 0)) return;
  const now = Date.now();
  const payload = serializePlayerSnapshot();
  const tbPlaying = payload ? !!payload.is_playing : false;
  const tbHasTrack = Boolean(state.player.currentTrack);
  const tbKey = `${tbPlaying ? 1 : 0}:${tbHasTrack ? 1 : 0}`;
  if (!window.AmorikNative && tbKey !== lastTaskbarStateKey) {
    lastTaskbarStateKey = tbKey;
    fetch('/api/native/playback-state', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ playing: tbPlaying, has_track: tbHasTrack }),
      keepalive: true,
    }).catch(() => {});
  }
  if (!force && now - lastNativeSyncMs < 2000) return;
  lastNativeSyncMs = now;
  if (!payload) return;
  try {
    localStorage.setItem('amorik_player_state', JSON.stringify(payload.full_state));
  } catch {}
  try {
    if (window.AmorikNative && typeof window.AmorikNative.updatePlaybackState === 'function') {
      window.AmorikNative.updatePlaybackState(JSON.stringify(payload));
    }
  } catch {}
}

function restorePlayerSnapshot() {
  if (state.player.currentTrack) return false;
  let saved = null;
  try {
    if (window.AmorikNative && typeof window.AmorikNative.getPlaybackState === 'function') {
      const raw = window.AmorikNative.getPlaybackState();
      if (raw) {
        const parsed = JSON.parse(raw);
        saved = parsed && parsed.full_state ? parsed.full_state : parsed;
      }
    }
  } catch {}
  if (!saved) {
    try {
      const raw = localStorage.getItem('amorik_player_state');
      if (raw) saved = JSON.parse(raw);
    } catch {}
  }
  if (!saved || !saved.track) return false;

  const tr = saved.track;
  state.player.queue = Array.isArray(saved.queue) && saved.queue.length ? saved.queue : [tr];
  state.player.order = Array.isArray(saved.order) && saved.order.length ? saved.order : [0];
  state.player.cursor = Number.isFinite(saved.cursor) ? saved.cursor : 0;
  state.player.shuffle = !!saved.shuffle;
  state.player.repeat = saved.repeat || 'off';
  state.player.currentTrack = tr;
  state.player.playing = false;
  state.player.sourceView = saved.source_view || null;
  state.player.sourcePlaylistId = saved.source_playlist_id ?? null;

  els.shuffleBtn.classList.toggle('active', state.player.shuffle);
  if (els.mShuffleBtn) els.mShuffleBtn.classList.toggle('active', state.player.shuffle);
  if (els.repeatOneBadge) els.repeatOneBadge.classList.toggle('hidden', state.player.repeat !== 'one');
  els.repeatBtn.classList.toggle('active', state.player.repeat !== 'off');
  if (els.mRepeatBtn) els.mRepeatBtn.classList.toggle('active', state.player.repeat !== 'off');
  if (els.mRepeatOneBadge) els.mRepeatOneBadge.classList.toggle('hidden', state.player.repeat !== 'one');

  const resumeSec = Math.max(0, Number(saved.position_ms || 0) / 1000);
  const durSec = Math.max(resumeSec, Number(saved.duration_ms || tr.duration_ms || 0) / 1000);
  const srcUrl = tr.stream_url || (tr.id ? `/api/tracks/${tr.id}/stream` : '');
  if (useNativeIosAudio()) {
    state.player.nativeCurrentTime = resumeSec;
    state.player.nativeDuration = durSec;
    syncNativeIosQueue(false);
    if (resumeSec > 0.5) {
      setAudioSeekSec(resumeSec);
    }
  } else if (srcUrl) {
    els.audioPlayer.src = srcUrl;
    if (resumeSec > 0.5) {
      const applyResumeTime = () => {
        try {
          if (Number.isFinite(els.audioPlayer.duration) && resumeSec < els.audioPlayer.duration) {
            els.audioPlayer.currentTime = resumeSec;
          }
        } catch {}
      };
      els.audioPlayer.addEventListener('loadedmetadata', applyResumeTime, { once: true });
    }
  }

  setSeekUi(resumeSec, durSec);
  updateNowPlayingUI();
  updatePlayButtons();
  renderQueueDrawer();
  updateMediaSession(tr);
  setupTrackVideoBackground(tr);
  return true;
}

window.__amorikNativeAudioEvent = (raw) => {
  if (!useNativeIosAudio()) return;
  let ev = null;
  try {
    ev = typeof raw === 'string' ? JSON.parse(raw) : raw;
  } catch {}
  if (!ev || typeof ev !== 'object') return;

  const evType = ev.type || '';
  if (evType === 'queue_appended' && Array.isArray(ev.tracks)) {
    const startLen = state.player.queue.length;
    for (const rawTr of ev.tracks) {
      state.player.queue.push({
        id: rawTr.id || null,
        title: rawTr.title || 'Трек',
        artist: rawTr.artist || '',
        duration_ms: rawTr.duration_ms || 0,
        cover_url: rawTr.cover_url || null,
        stream_url: rawTr.stream_url || '',
        source_url: rawTr.source_url || '',
        source_type: (rawTr.source_url || '').includes('soundcloud') ? 'soundcloud' : 'youtube',
        isExternal: !rawTr.id,
        is_liked: !!rawTr.is_liked,
        loudness_gain: rawTr.loudness_gain || 1.0,
      });
      state.player.order.push(startLen + (state.player.order.length - startLen));
    }
    if (Number.isFinite(Number(ev.cursor))) state.player.cursor = Number(ev.cursor);
    const curTr = state.player.queue[state.player.order[state.player.cursor]] || null;
    if (curTr) {
      state.player.currentTrack = curTr;
      updateNowPlayingUI();
      renderQueueDrawer();
      toast('Плейлист закончился — играют рекомендации', 'ok');
    }
    return;
  }
  const gCur = Number(ev.global_cursor);
  let trackChanged = false;

  if (Number.isFinite(gCur) && gCur >= 0 && gCur < state.player.order.length) {
    if (gCur !== state.player.cursor) {
      state.player.cursor = gCur;
      const qIdx = state.player.order[gCur];
      const targetTr = state.player.queue[qIdx] || null;
      if (targetTr) {
        state.player.currentTrack = targetTr;
        trackChanged = true;
      }
    }
  }

  const tr = state.player.currentTrack;
  const curSec = Math.max(0, Number(ev.current_time || 0));
  const durSec = Math.max(0, Number(ev.duration || 0)) || ((tr && tr.duration_ms) || 0) / 1000;
  state.player.nativeCurrentTime = curSec;
  state.player.nativeSyncPerfMs = (typeof performance !== 'undefined' && performance.now) ? performance.now() : Date.now();
  state.player.nativeBuffering = !!ev.buffering;
  if (durSec > 0) state.player.nativeDuration = durSec;
  state.player.wantPlaying = !!ev.want_playing;
  state.player.playing = !!ev.playing;

  if (trackChanged && tr) {
    state.lyrics.activeLineIdx = -1;
    clearBgVideo();
    if (state.player._videoBgTimer) {
      clearTimeout(state.player._videoBgTimer);
      state.player._videoBgTimer = null;
    }
    setSeekUi(curSec, durSec);
    updateNowPlayingUI();
    renderQueueDrawer();
    updatePlayButtons();
    pushNativeAndStoreState(true);
    if (state.activeView === 'lyrics') {
      state.lyrics.editMode = false;
      renderLyricsMainView(tr);
    } else if (state.lyrics.mobileOpen) {
      loadTrackLyrics(tr).then(() => {
        renderMobileLyricsPanel();
        startLyricsAnimationLoop();
      }).catch(() => {});
    }
    if (state.player.order.length > 500) {
      const nearStart = gCur > 0 && gCur <= state.player._nativeWinStart + 5;
      const nearEnd = gCur >= state.player._nativeWinEnd - 15 && state.player._nativeWinEnd < state.player.order.length;
      if (nearStart || nearEnd) syncNativeIosQueue(false);
    }
  }

  if (evType === 'waiting' || evType === 'trackchange') {
    setLoadingSpinner(Boolean(ev.buffering || evType === 'trackchange'));
    updatePlayButtons();
  } else if (evType === 'playing') {
    setLoadingSpinner(false);
    if (!state.player.seeking) setSeekUi(curSec, durSec);
    updatePlayButtons();
    syncVideoPlayback();
    if (tr && tr.id && !tr.isExternal && !tr._metaSyncedOnPlay) {
      tr._metaSyncedOnPlay = true;
      api(`/api/tracks/${tr.id}`).then((fresh) => applyRefreshedTrackMeta(fresh)).catch(() => {});
    }
    if (tr && !state.player.hasVideoBg && trackVideoKey(tr) !== state.player.videoTrackId && !state.player._videoBgTimer) {
      state.player._videoBgTimer = setTimeout(() => {
        state.player._videoBgTimer = null;
        if (state.player.currentTrack === tr && state.player.playing) {
          setupTrackVideoBackground(tr);
        }
      }, 900);
    }
  } else if (evType === 'pause' || evType === 'ended') {
    setLoadingSpinner(false);
    state.player.playing = false;
    updatePlayButtons();
    if (els.bgVideo && !els.bgVideo.paused) els.bgVideo.pause();
    pushNativeAndStoreState(true);
  } else if (evType === 'loadedmetadata' || evType === 'seeked' || evType === 'sync') {
    if (!state.player.seeking) setSeekUi(curSec, durSec);
    setLoadingSpinner(!!ev.buffering);
    updatePlayButtons();
    if (evType === 'sync') updateNowPlayingUI();
  } else if (evType === 'timeupdate') {
    if (!state.player.seeking) setSeekUi(curSec, durSec);
    updateSyncedLyricsHighlight(curSec);
    pushNativeAndStoreState(false);
    if (!document.hidden && state.player.hasVideoBg && els.bgVideo && els.bgVideo.readyState >= 2) {
      const vDur = els.bgVideo.duration;
      if (Number.isFinite(vDur) && vDur > 2) {
        const target = curSec % vDur;
        if (Math.abs(els.bgVideo.currentTime - target) > 1.5) {
          els.bgVideo.currentTime = target;
        }
      }
    }
  } else if (evType === 'error') {
    setLoadingSpinner(false);
    updatePlayButtons();
    toast(ev.error || 'Не удалось воспроизвести трек', 'err');
  }
};

window.__amorikNativeCmd = (cmd, arg) => {
  if (useNativeIosAudio()) {
    if (cmd === 'toggle_like') {
      likeCurrentTrack().then(() => {
        syncNativeIosQueue(false);
        pushNativeAndStoreState(true);
      }).catch(() => {});
    } else if (cmd === 'stop') {
      state.player.wantPlaying = false;
      state.player.suppressNativeSyncUntil = Date.now() + 3000;
      flushListenMs(true);
      state.player.playing = false;
      setLoadingSpinner(false);
      updatePlayButtons();
      syncVideoPlayback();
      pushNativeAndStoreState(true);
    } else if (cmd === 'toggle_shuffle') {
      toggleShuffle();
      pushNativeAndStoreState(true);
    }
    return;
  }

  if (cmd === 'toggle') {
    togglePlayPause();
  } else if (cmd === 'play') {
    if (!state.player.currentTrack) {
      restorePlayerSnapshot();
    }
    state.player.wantPlaying = true;
    if (state.player.currentTrack && els.audioPlayer.paused) {
      els.audioPlayer.play().catch(() => {});
    }
  } else if (cmd === 'pause') {
    state.player.wantPlaying = false;
    if (!els.audioPlayer.paused) {
      els.audioPlayer.pause();
    }
  } else if (cmd === 'next') {
    playNext(true);
  } else if (cmd === 'prev') {
    playPrev();
  } else if (cmd === 'toggle_like') {
    likeCurrentTrack().then(() => pushNativeAndStoreState(true)).catch(() => {});
  } else if (cmd === 'toggle_shuffle') {
    toggleShuffle();
    pushNativeAndStoreState(true);
  } else if (cmd === 'seek') {
    const targetSec = Math.max(0, Number(arg || 0) / 1000);
    const dur = Number.isFinite(els.audioPlayer.duration) && els.audioPlayer.duration > 0
      ? els.audioPlayer.duration
      : ((state.player.currentTrack && state.player.currentTrack.duration_ms) || 0) / 1000;
    if (Number.isFinite(targetSec)) {
      try { els.audioPlayer.currentTime = targetSec; } catch {}
    }
    setSeekUi(targetSec, dur);
    pushNativeAndStoreState(true);
  } else if (cmd === 'stop') {
    state.player.wantPlaying = false;
    state.player.suppressNativeSyncUntil = Date.now() + 3000;
    flushListenMs(true);
    try {
      if (!els.audioPlayer.paused) els.audioPlayer.pause();
    } catch {}
    state.player.playing = false;
    setLoadingSpinner(false);
    updatePlayButtons();
    syncVideoPlayback();
  }
};

window.__amorikHandleBack = () => {
  if (els.contextMenu && !els.contextMenu.classList.contains('hidden')) {
    closeContextMenu();
    return 'handled';
  }
  if (els.modalBackdrop && !els.modalBackdrop.classList.contains('hidden')) {
    closeModal();
    return 'handled';
  }
  if (els.mobilePlayerSheet && !els.mobilePlayerSheet.classList.contains('hidden')) {
    if (state.lyrics.mobileOpen) {
      setMobileLyricsVisible(false);
    } else {
      els.mobilePlayerSheet.classList.add('hidden');
    }
    return 'handled';
  }
  if (state.queueDrawerOpen && els.queueDrawer && !els.queueDrawer.classList.contains('hidden')) {
    state.queueDrawerOpen = false;
    els.queueDrawer.classList.add('hidden');
    if (els.queueToggleBtn) els.queueToggleBtn.classList.remove('active-accent');
    return 'handled';
  }
  if (state.activeView === 'lyrics') {
    closeLyricsMainView();
    return 'handled';
  }
  if (state.navHistory.length) {
    const prev = state.navHistory.pop();
    switchView(prev.view, prev.playlistId ?? null, false);
    return 'handled';
  }
  return 'root';
};

window.__amorikOnResume = () => {
  if (!state.player.currentTrack) {
    restorePlayerSnapshot();
  }
  if (useNativeIosAudio()) {
    try { window.AmorikNative.nativeCommand('emitState', 0); } catch {}
  } else {
    state.player.playing = !!(els.audioPlayer && !els.audioPlayer.paused);
  }
  const tr = state.player.currentTrack;
  updateNowPlayingUI();
  updatePlayButtons();
  renderQueueDrawer();
  if (tr) {
    const dur = getAudioDuration();
    setSeekUi(getAudioCurrentTime(), dur);
    if (!document.hidden && !state.prefs.perfMode && state.prefs.videoBgMode !== 'off') {
      if (!state.player.hasVideoBg && trackVideoKey(tr) !== state.player.videoTrackId) {
        setupTrackVideoBackground(tr);
      } else {
        syncVideoPlayback();
      }
    }
    pushNativeAndStoreState(true);
  }
};

function setSeekUi(cur, dur) {
  const ratio = dur > 0 ? Math.max(0, Math.min(1, cur / dur)) : 0;
  const sliderVal = String(Math.round(ratio * 1000));
  const pctStr = `${(ratio * 100).toFixed(2)}%`;

  els.seekSlider.value = sliderVal;
  els.seekSlider.style.setProperty('--progress', pctStr);
  els.currentTimeLabel.textContent = fmtTime(cur);
  els.durationLabel.textContent = fmtTime(dur);

  els.mobileSeekSlider.value = sliderVal;
  els.mobileSeekSlider.style.setProperty('--progress', pctStr);
  els.mobileCurTime.textContent = fmtTime(cur);
  els.mobileDurTime.textContent = fmtTime(dur);
}

function setVolumeUi(vol, isMuted) {
  const pct = isMuted ? 0 : Math.round(Math.max(0, Math.min(1, vol)) * 100);
  els.volumeSlider.value = String(pct);
  els.volumeSlider.style.setProperty('--progress', `${pct}%`);
  updateVolumeIcon();
}

function initAudioListeners() {
  const a = els.audioPlayer;
  const initVol = loadStoredVolume();
  state.player.volume = initVol;
  state.player.lastVolume = initVol > 0.02 ? initVol : 0.85;
  state.player.muted = initVol === 0;
  a.volume = initVol;
  a.muted = state.player.muted;
  setVolumeUi(initVol, state.player.muted);

  if (els.bgVideo) {
    const onBgVideoReady = () => {
      const curKey = trackVideoKey(state.player.currentTrack);
      if (state.player.videoTrackId && curKey && curKey === state.player.videoTrackId) {
        state.player.hasVideoBg = true;
        applyVisualPrefs();
        syncVideoPlayback();
      }
    };
    els.bgVideo.addEventListener('canplay', onBgVideoReady);
    els.bgVideo.addEventListener('loadeddata', onBgVideoReady);
    els.bgVideo.addEventListener('error', () => {
      clearBgVideo();
    });
  }

  if (useNativeIosAudio()) {
    return;
  }

  a.addEventListener('play', () => {
    const ctx = ensureWebAudioLoudnessGraph();
    if (ctx && ctx.state === 'suspended') ctx.resume().catch(() => {});
    applyTrackLoudnessGain(state.player.currentTrack);
    state.player.playing = true;
    updatePlayButtons();
    syncVideoPlayback();
    pushNativeAndStoreState(true);
  });

  a.addEventListener('waiting', () => setLoadingSpinner(true));
  a.addEventListener('playing', () => {
    setLoadingSpinner(false);
    const tr = state.player.currentTrack;
    if (tr) {
      tr._lastProgressAt = Date.now();
      if (tr.id && !tr.isExternal) {
        if (listenTracker.trackId && listenTracker.trackId !== tr.id) flushListenMs(true);
        listenTracker.trackId = tr.id;
        listenTracker.lastTickMs = Date.now();
      }
    }
    syncVideoPlayback();
    pushNativeAndStoreState(true);
  });
  a.addEventListener('canplay', () => setLoadingSpinner(false));
  a.addEventListener('pause', () => {
    setLoadingSpinner(false);
    state.player.playing = false;
    listenTracker.lastTickMs = 0;
    flushListenMs(true);
    updatePlayButtons();
    if (els.bgVideo && !els.bgVideo.paused) els.bgVideo.pause();
    pushNativeAndStoreState(true);
  });

  a.addEventListener('loadedmetadata', () => {
    if (!state.player.seeking) {
      const dur = Number.isFinite(a.duration) && a.duration > 0
        ? a.duration
        : ((state.player.currentTrack && state.player.currentTrack.duration_ms) || 0) / 1000;
      setSeekUi(a.currentTime || 0, dur);
    }
    const tr = state.player.currentTrack;
    if (tr && tr.id && !tr.isExternal && !tr._metaSyncedOnPlay) {
      tr._metaSyncedOnPlay = true;
      api(`/api/tracks/${tr.id}`).then((fresh) => applyRefreshedTrackMeta(fresh)).catch(() => {});
    }
    pushNativeAndStoreState(true);
  });

  a.addEventListener('seeked', () => {
    pushNativeAndStoreState(true);
  });

  a.addEventListener('timeupdate', () => {
    if (state.player.seeking) return;
    const dur = Number.isFinite(a.duration) && a.duration > 0
      ? a.duration
      : ((state.player.currentTrack && state.player.currentTrack.duration_ms) || 0) / 1000;
    const cur = a.currentTime || 0;
    const tr = state.player.currentTrack;
    if (tr) {
      if (cur > 0.5) tr._lastGoodSec = cur;
      tr._lastProgressAt = Date.now();
      if (!a.paused && tr.id && !tr.isExternal) {
        const now = Date.now();
        if (listenTracker.trackId === tr.id && listenTracker.lastTickMs > 0) {
          const dt = now - listenTracker.lastTickMs;
          if (dt > 0 && dt <= 4000) listenTracker.accMs += dt;
        }
        listenTracker.trackId = tr.id;
        listenTracker.lastTickMs = now;
        if (listenTracker.accMs >= 10000) flushListenMs(false);
      }
    }
    setSeekUi(cur, dur);
    updateSyncedLyricsHighlight(cur);
    pushNativeAndStoreState(false);

    // Keep background video synced with audio timestamp cleanly when visible
    if (!document.hidden && state.player.hasVideoBg && els.bgVideo && els.bgVideo.readyState >= 2) {
      const vDur = els.bgVideo.duration;
      if (Number.isFinite(vDur) && vDur > 2) {
        const target = cur % vDur;
        if (Math.abs(els.bgVideo.currentTime - target) > 1.5) {
          els.bgVideo.currentTime = target;
        }
      }
    }
  });

  a.addEventListener('ended', () => {
    setLoadingSpinner(false);
    listenTracker.lastTickMs = 0;
    flushListenMs(true);
    if (state.player.repeat === 'one') {
      a.currentTime = 0;
      a.play().catch(() => {});
      return;
    }
    playNext(false);
  });

  a.addEventListener('error', () => {
    const tr = state.player.currentTrack;
    if (!tr || !state.player.wantPlaying) {
      setLoadingSpinner(false);
      return;
    }
    recoverAudioPlayback(tr, a, (tr._retryCount || 0) >= 1);
  });

  a.addEventListener('stalled', () => {
    const tr = state.player.currentTrack;
    if (!tr || !state.player.wantPlaying || a.paused) return;
    if (Date.now() - (tr._lastProgressAt || 0) > 15000) {
      recoverAudioPlayback(tr, a, (tr._retryCount || 0) >= 1);
    }
  });

  setInterval(() => {
    const tr = state.player.currentTrack;
    if (!tr || !state.player.wantPlaying || !state.player.playing || a.paused || a.ended) return;
    if ((a.readyState < 3 || a.networkState === 3) && Date.now() - (tr._lastProgressAt || 0) > 18000) {
      recoverAudioPlayback(tr, a, (tr._retryCount || 0) >= 1);
    }
  }, 4500);
}

function trackVideoKey(track) {
  if (!track) return null;
  if (track.id) return `id:${track.id}`;
  if (track.source_url) return `ext:${track.source_url}`;
  return null;
}

function setLoadingSpinner(on) {
  const active = !!on;
  if (els.playerSpinner) els.playerSpinner.classList.toggle('hidden', !active);
  if (els.playPauseBtn) els.playPauseBtn.classList.toggle('loading', active);
  if (els.mPlayBtn) els.mPlayBtn.classList.toggle('loading', active);
  const ms = $('mPlayerSpinner');
  if (ms) ms.classList.toggle('hidden', !active);
}

function recoverAudioPlayback(tr, a, forceRecover = false) {
  const baseSrc = (tr && tr._baseStreamUrl) || (tr && (tr.stream_url || (tr.id ? `/api/tracks/${tr.id}/stream` : ''))) || '';
  if (tr && baseSrc && (tr._retryCount || 0) < 3) {
    const resumeSec = Number.isFinite(a.currentTime) && a.currentTime > 1.5 ? a.currentTime : (tr._lastGoodSec || 0);
    tr._retryCount = (tr._retryCount || 0) + 1;
    tr._lastProgressAt = Date.now();
    setLoadingSpinner(true);
    const retrySeq = state.player.cursor;
    setTimeout(() => {
      if (state.player.currentTrack !== tr || state.player.cursor !== retrySeq) return;
      const sep = baseSrc.includes('?') ? '&' : '?';
      const recParam = forceRecover ? 'recover=true&' : '';
      a.src = `${baseSrc}${sep}${recParam}_r=${Date.now()}`;
      if (resumeSec > 1.5) {
        const restorePos = () => {
          const dur = Number.isFinite(a.duration) ? a.duration : ((tr.duration_ms || 0) / 1000);
          if (dur > resumeSec + 2) {
            try { a.currentTime = resumeSec; } catch {}
          }
        };
        a.addEventListener('loadedmetadata', restorePos, { once: true });
      }
      a.play().catch(() => {});
      if (tr.id && !tr.isExternal) {
        api(`/api/tracks/${tr.id}`).then((fresh) => applyRefreshedTrackMeta(fresh)).catch(() => {});
      }
    }, tr._retryCount === 1 ? 450 : 1100);
    return;
  }

  setLoadingSpinner(false);
  if (tr && tr.id && state.player.queue.length > 1 && state.player.wantPlaying) {
    toast(`Не удалось воспроизвести «${tr.title}» — переключение на следующий`, 'err');
    const skipSeq = state.player.cursor;
    setTimeout(() => {
      if (state.player.currentTrack === tr && state.player.cursor === skipSeq && state.player.wantPlaying) {
        playNext(false);
      }
    }, 900);
  } else {
    toast('Не удалось воспроизвести трек — попробуйте сменить источник', 'err');
  }
}

function syncTrackFieldsInto(target, fresh) {
  if (!target || !fresh) return;
  target.source_type = fresh.source_type;
  target.source_url = fresh.source_url;
  target.source_id = fresh.source_id;
  target.source_title = fresh.source_title;
  target.is_cached = !!fresh.is_cached;
  target.is_video_cached = !!fresh.is_video_cached;
  target.has_video = !!fresh.has_video;
  target.video_file = fresh.video_file || null;
  target.cover_url = fresh.cover_url || target.cover_url;
  target.cover_remote_url = fresh.cover_remote_url || target.cover_remote_url;
  target.duration_ms = fresh.duration_ms || target.duration_ms;
  target.is_liked = !!fresh.is_liked;
  if (typeof fresh.has_lyrics === 'boolean') target.has_lyrics = fresh.has_lyrics;
}

function applyRefreshedTrackMeta(fresh) {
  if (!fresh || !fresh.id) return;
  const cur = state.player.currentTrack;
  const srcChanged = cur && cur.id === fresh.id && (cur.source_type !== fresh.source_type || cur.video_file !== fresh.video_file);
  if (cur && cur.id === fresh.id) {
    syncTrackFieldsInto(cur, fresh);
    updateNowPlayingUI();
    renderQueueDrawer();
    updateMediaSession(cur);
    pushNativeAndStoreState(true);
    syncNativeIosQueue(false);
    if (srcChanged) setupTrackVideoBackground(cur);
  }
  for (const qt of state.player.queue) {
    if (qt && qt.id === fresh.id) syncTrackFieldsInto(qt, fresh);
  }
  for (const lt of state.tracksList) {
    if (lt && lt.id === fresh.id) syncTrackFieldsInto(lt, fresh);
  }
  if (state.activePlaylist && Array.isArray(state.activePlaylist.tracks)) {
    for (const pt of state.activePlaylist.tracks) {
      if (pt && pt.id === fresh.id) syncTrackFieldsInto(pt, fresh);
    }
  }
  const row = document.querySelector(`.track-row[data-track-id="${fresh.id}"]`);
  if (row) {
    const srcCol = row.querySelector('.track-source-col');
    if (srcCol) srcCol.innerHTML = sourceBadge(fresh.source_type);
  }
}

function schedulePrewarmNext(curTrack) {
  if (state.player._prepareTimer) {
    clearTimeout(state.player._prepareTimer);
    state.player._prepareTimer = null;
  }
  if (useNativeIosAudio()) return;
  if (!curTrack || !state.player.order.length) return;
  const nextPos = state.player.cursor + 1;
  if (nextPos >= state.player.order.length) return;
  const qIdx = state.player.order[nextPos];
  const nextTr = state.player.queue[qIdx];
  if (!nextTr || nextTr.isExternal || !nextTr.id || nextTr.is_cached) return;
  const key = `${nextTr.id}:${nextTr.source_url || ''}`;
  if (state.player._lastPreparedKey === key) return;
  state.player._prepareTimer = setTimeout(() => {
    if (!state.player.wantPlaying) return;
    state.player._lastPreparedKey = key;
    api(`/api/tracks/${nextTr.id}/prepare`, { method: 'POST' })
      .then((res) => { if (res && res.track) applyRefreshedTrackMeta(res.track); })
      .catch(() => {});
  }, 450);
}

function sanitizePlaylistDesc(desc) {
  return String(desc || '')
    .replace(/\s*\([^)]*(?:spotify_import|spotify_seed|yandex_import|yandex|youtube|soundcloud|import)[^)]*\)/gi, '')
    .trim();
}

function bigPlaySvgHtml(isPause) {
  return isPause
    ? '<svg width="22" height="22" viewBox="0 0 24 24" fill="currentColor"><rect x="6" y="4" width="4" height="16" rx="1"/><rect x="14" y="4" width="4" height="16" rx="1"/></svg>'
    : '<svg width="22" height="22" viewBox="0 0 24 24" fill="currentColor"><polygon points="6,4 20,12 6,20"/></svg>';
}

function isActivePlaylistLoaded(plId, tracks) {
  const cur = state.player.currentTrack;
  if (!cur || !cur.id || cur.isExternal) return false;
  const list = Array.isArray(tracks) ? tracks : (state.activePlaylist && state.activePlaylist.tracks) || state.tracksList;
  const inList = Array.isArray(list) && list.some((t) => t.id === cur.id);
  if (!inList) return false;
  if (state.player.sourceView) {
    return state.player.sourceView === 'playlist' && state.player.sourcePlaylistId === plId;
  }
  return true;
}

function isActiveCollectionLoaded(viewName, tracks) {
  const cur = state.player.currentTrack;
  if (!cur || !cur.id || cur.isExternal) return false;
  const list = Array.isArray(tracks) ? tracks : state.tracksList;
  const inList = Array.isArray(list) && list.some((t) => t.id === cur.id);
  if (!inList) return false;
  if (state.player.sourceView) {
    return state.player.sourceView === viewName;
  }
  return true;
}

function updatePlayButtons() {
  const playing = state.player.playing;
  const cur = state.player.currentTrack;
  els.playIcon.classList.toggle('hidden', playing);
  els.pauseIcon.classList.toggle('hidden', !playing);
  if (els.mPlayBtn) {
    const isLoad = els.mPlayBtn.classList.contains('loading');
    els.mPlayBtn.innerHTML = playing
      ? `<svg width="32" height="32" viewBox="0 0 24 24" fill="currentColor"><rect x="6" y="4" width="4" height="16" rx="1"/><rect x="14" y="4" width="4" height="16" rx="1"/></svg><span id="mPlayerSpinner" class="btn-spinner ${isLoad ? '' : 'hidden'}"></span>`
      : `<svg width="32" height="32" viewBox="0 0 24 24" fill="currentColor"><polygon points="6,4 20,12 6,20"/></svg><span id="mPlayerSpinner" class="btn-spinner ${isLoad ? '' : 'hidden'}"></span>`;
  }
  const plBtn = $('plPlayBtn');
  if (plBtn && state.activeView === 'playlist' && state.activePlaylist) {
    const plActivePlaying = playing && isActivePlaylistLoaded(state.activePlaylist.id, state.activePlaylist.tracks);
    plBtn.innerHTML = bigPlaySvgHtml(plActivePlaying);
    plBtn.title = plActivePlaying ? 'Пауза' : 'Слушать плейлист';
    plBtn.classList.toggle('is-playing', plActivePlaying);
  }
  const colBtn = $('colPlayBtn');
  if (colBtn && (state.activeView === 'liked' || state.activeView === 'all')) {
    const colActivePlaying = playing && isActiveCollectionLoaded(state.activeView, state.tracksList);
    colBtn.innerHTML = bigPlaySvgHtml(colActivePlaying);
    colBtn.title = colActivePlaying ? 'Пауза' : 'Воспроизвести';
    colBtn.classList.toggle('is-playing', colActivePlaying);
  }
  document.querySelectorAll('.track-row').forEach((row) => {
    const id = Number(row.dataset.trackId);
    const isThis = Boolean(cur && !cur.isExternal && cur.id === id);
    row.classList.toggle('playing', isThis);
    const eq = row.querySelector('.eq-bars');
    if (eq) eq.classList.toggle('paused', !playing);
  });
  document.querySelectorAll('[data-ext-play]').forEach((btn) => {
    const u = btn.dataset.extPlay;
    const isThis = playing && cur && cur.source_url && cur.source_url === u;
    btn.innerHTML = isThis
      ? '<svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor"><rect x="6" y="4" width="4" height="16"/><rect x="14" y="4" width="4" height="16"/></svg>'
      : '<svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor"><polygon points="6,4 20,12 6,20"/></svg>';
  });
}

function clearBgVideo() {
  state.player.hasVideoBg = false;
  state.player.videoTrackId = null;
  if (els.bgVideo) {
    els.bgVideo.pause();
    els.bgVideo.removeAttribute('src');
    els.bgVideo.load();
  }
  applyVisualPrefs();
}

function syncVideoPlayback() {
  if (!state.player.hasVideoBg || !els.bgVideo) return;
  if (document.hidden || state.prefs.perfMode || state.prefs.videoBgMode === 'off') {
    els.bgVideo.pause();
    return;
  }
  if (state.player.playing) {
    els.bgVideo.play().catch(() => {});
  } else {
    els.bgVideo.pause();
  }
}

async function setupTrackVideoBackground(track, force = false) {
  clearBgVideo();
  if (!track || state.prefs.perfMode || state.prefs.videoBgMode === 'off') {
    updateVideoQuickButton();
    return;
  }
  if (track.source_type === 'local' && !track.video_file && !force) {
    updateVideoQuickButton();
    return;
  }

  const key = trackVideoKey(track);
  const reqSeq = ++state.player.videoReqSeq;
  const wantForce = force || state.prefs.videoBgMode === 'always';
  try {
    const infoUrl = track.isExternal
      ? `/api/media/video-info-external?url=${encodeURIComponent(track.source_url || '')}&force=${wantForce ? 'true' : 'false'}`
      : `/api/tracks/${track.id}/video-info?force=${wantForce ? 'true' : 'false'}`;
    const info = await api(infoUrl);
    if (reqSeq !== state.player.videoReqSeq) return;
    if (!state.player.currentTrack || trackVideoKey(state.player.currentTrack) !== key) return;

    const allow = wantForce ? info.has_video : info.is_full_video;
    if (!allow || !info.video_url) {
      updateVideoQuickButton();
      return;
    }

    state.player.videoTrackId = key;
    els.bgVideo.src = info.video_url;
    els.bgVideo.load();
    updateVideoQuickButton();
  } catch {
    updateVideoQuickButton();
  }
}

function buildOrder(len, startIdx) {
  const order = Array.from({ length: len }, (_, i) => i);
  if (state.player.shuffle && len > 1) {
    const rest = order.filter((i) => i !== startIdx);
    for (let i = rest.length - 1; i > 0; i--) {
      const j = Math.floor(Math.random() * (i + 1));
      [rest[i], rest[j]] = [rest[j], rest[i]];
    }
    return [startIdx, ...rest];
  }
  return order;
}

function setQueueAndPlay(tracks, startIdx = 0, sourceCtx = null) {
  if (!tracks || !tracks.length) return;
  if (sourceCtx) {
    state.player.sourceView = sourceCtx.view || null;
    state.player.sourcePlaylistId = sourceCtx.playlistId ?? null;
  } else {
    state.player.sourceView = null;
    state.player.sourcePlaylistId = null;
  }
  state.player.queue = tracks.slice();
  const safeIdx = Math.max(0, Math.min(tracks.length - 1, startIdx));
  state.player.order = buildOrder(tracks.length, safeIdx);
  state.player.cursor = state.player.shuffle ? 0 : safeIdx;
  playCurrentCursor();
  renderQueueDrawer();
}

function playCurrentCursor(forceRecover = false) {
  const qIdx = state.player.order[state.player.cursor];
  const tr = state.player.queue[qIdx];
  if (!tr) return;

  listenTracker.lastTickMs = 0;
  flushListenMs(true);
  listenTracker.trackId = (tr.id && !tr.isExternal) ? tr.id : null;
  listenTracker.accMs = 0;

  if (state.player._videoBgTimer) {
    clearTimeout(state.player._videoBgTimer);
    state.player._videoBgTimer = null;
  }
  clearBgVideo();

  state.player.currentTrack = tr;
  state.player.wantPlaying = true;
  state.player.playing = false;
  state.lyrics.activeLineIdx = -1;
  tr._retryCount = 0;
  tr._lastGoodSec = 0;
  tr._lastProgressAt = Date.now();
  tr._baseStreamUrl = tr.stream_url || `/api/tracks/${tr.id}/stream`;
  setLoadingSpinner(true);
  setSeekUi(0, (tr.duration_ms || 0) / 1000);
  updateNowPlayingUI();
  updatePlayButtons();
  renderQueueDrawer();
  updateMediaSession(tr);
  pushNativeAndStoreState(true);

  if (useNativeIosAudio()) {
    state.player.nativeCurrentTime = 0;
    state.player.nativeDuration = (tr.duration_ms || 0) / 1000;
    state.player.nativeSyncPerfMs = 0;
    state.player.nativeBuffering = true;
    try {
      window.AmorikNative.nativePlayQueue(JSON.stringify(buildNativeQueuePayload({ force_recover: !!forceRecover })));
    } catch {}
  } else {
    try {
      if (!els.audioPlayer.paused) els.audioPlayer.pause();
    } catch {}
    const ctx = ensureWebAudioLoudnessGraph();
    if (ctx && ctx.state === 'suspended') ctx.resume().catch(() => {});
    applyTrackLoudnessGain(tr);
    els.audioPlayer.src = tr._baseStreamUrl;
    els.audioPlayer.play().catch((err) => {
      setLoadingSpinner(false);
      if (err && err.name !== 'AbortError') {
        toast('Нажмите воспроизведение для запуска звука', 'ok');
      }
    });

    if (tr.id) {
      api(`/api/tracks/${tr.id}/play`, { method: 'POST' })
        .then((fresh) => applyRefreshedTrackMeta(fresh))
        .catch(() => {});
    }
    schedulePrewarmNext(tr);
    state.player._videoBgTimer = setTimeout(() => {
      state.player._videoBgTimer = null;
      if (state.player.currentTrack === tr && state.player.wantPlaying) {
        setupTrackVideoBackground(tr);
      }
    }, 700);
  }

  if (state.activeView === 'lyrics') {
    state.lyrics.editMode = false;
    renderLyricsMainView(tr);
  } else if (state.lyrics.mobileOpen) {
    loadTrackLyrics(tr).then(() => {
      renderMobileLyricsPanel();
      startLyricsAnimationLoop();
    }).catch(() => {});
  }
}

function playTrackFromList(trackId, list, sourceCtx = null) {
  const sourceList = list || state.tracksList || [];
  const idx = sourceList.findIndex((t) => Number(t.id) === Number(trackId));
  if (idx >= 0) {
    setQueueAndPlay(sourceList, idx, sourceCtx);
  }
}

function playNext(manual = true) {
  if (!state.player.order.length) return;
  if (state.player.cursor + 1 < state.player.order.length) {
    state.player.cursor += 1;
    playCurrentCursor();
  } else if (state.player.repeat === 'all') {
    state.player.cursor = 0;
    playCurrentCursor();
  } else if (!manual && state.player.sourceView === 'playlist' && state.player.sourcePlaylistId) {
    continueWithPlaylistRecommendations(state.player.sourcePlaylistId);
  } else if (manual) {
    state.player.cursor = 0;
    playCurrentCursor();
  } else {
    state.player.wantPlaying = false;
    state.player.playing = false;
    if (useNativeIosAudio()) {
      try { window.AmorikNative.nativeCommand('stop', 0); } catch {}
    }
    updatePlayButtons();
    pushNativeAndStoreState(true);
  }
}

async function continueWithPlaylistRecommendations(playlistId) {
  try {
    setLoadingSpinner(true);
    const offset = state.player.queue.length;
    const res = await api(`/api/playlists/${playlistId}/recommendations?offset=${offset}&limit=10`);
    const items = (res.items || []).filter((x) => !!x.source_url);
    if (!items.length) {
      setLoadingSpinner(false);
      state.player.wantPlaying = false;
      state.player.playing = false;
      updatePlayButtons();
      pushNativeAndStoreState(true);
      return;
    }
    const baseIdx = state.player.queue.length;
    items.forEach((entry, idx) => {
      state.player.queue.push(extEntryToPlayerTrack(entry));
      state.player.order.push(baseIdx + idx);
    });
    state.player.cursor = state.player.order.length - items.length;
    toast('Плейлист закончился — продолжаем с рекомендациями', 'ok');
    playCurrentCursor();
    renderQueueDrawer();
  } catch {
    setLoadingSpinner(false);
    state.player.wantPlaying = false;
    state.player.playing = false;
    updatePlayButtons();
    pushNativeAndStoreState(true);
  }
}

function playPrev() {
  if (getAudioCurrentTime() > 3) {
    setAudioSeekSec(0);
    setSeekUi(0, getAudioDuration());
    return;
  }
  if (!state.player.order.length) return;
  if (state.player.cursor > 0) {
    state.player.cursor -= 1;
    playCurrentCursor();
  } else if (state.player.repeat === 'all') {
    state.player.cursor = state.player.order.length - 1;
    playCurrentCursor();
  } else {
    setAudioSeekSec(0);
    setSeekUi(0, getAudioDuration());
  }
}

function togglePlayPause() {
  if (!state.player.currentTrack) {
    if (state.tracksList.length) {
      setQueueAndPlay(state.tracksList, 0, {
        view: state.activeView,
        playlistId: state.activeView === 'playlist' ? state.activePlaylistId : null,
      });
    }
    return;
  }
  if (useNativeIosAudio()) {
    const isActive = Boolean(state.player.playing || state.player.wantPlaying);
    state.player.wantPlaying = !isActive;
    if (!isActive) setLoadingSpinner(true);
    try {
      window.AmorikNative.nativeCommand(isActive ? 'pause' : 'play', 0);
    } catch {}
    return;
  }
  if (els.audioPlayer.paused) {
    state.player.wantPlaying = true;
    els.audioPlayer.play().catch(() => {});
  } else {
    state.player.wantPlaying = false;
    els.audioPlayer.pause();
  }
}

function toggleShuffle() {
  state.player.shuffle = !state.player.shuffle;
  els.shuffleBtn.classList.toggle('active', state.player.shuffle);
  if (els.mShuffleBtn) els.mShuffleBtn.classList.toggle('active', state.player.shuffle);
  if (state.player.queue.length) {
    const curQIdx = state.player.order[state.player.cursor] ?? 0;
    state.player.order = buildOrder(state.player.queue.length, curQIdx);
    state.player.cursor = state.player.shuffle ? 0 : curQIdx;
    renderQueueDrawer();
    syncNativeIosQueue(false);
  }
}

function toggleRepeat() {
  const modes = ['off', 'all', 'one'];
  const next = modes[(modes.indexOf(state.player.repeat) + 1) % modes.length];
  state.player.repeat = next;
  els.repeatBtn.classList.toggle('active', next !== 'off');
  els.repeatOneBadge.classList.toggle('hidden', next !== 'one');
  if (els.mRepeatBtn) els.mRepeatBtn.classList.toggle('active', next !== 'off');
  if (els.mRepeatOneBadge) els.mRepeatOneBadge.classList.toggle('hidden', next !== 'one');
  syncNativeIosQueue(false);
}

function updateVolumeIcon() {
  const muted = state.player.muted || els.audioPlayer.volume === 0;
  els.volIconHigh.classList.toggle('hidden', muted);
  els.volIconMute.classList.toggle('hidden', !muted);
}

function updateNowPlayingUI() {
  const tr = state.player.currentTrack;
  if (!tr) {
    els.playerTitle.textContent = 'Выберите трек';
    els.playerArtist.textContent = 'AmorikFM';
    els.playerCover.classList.add('hidden');
    els.playerCoverFallback.classList.remove('hidden');
    els.playerSourceTag.classList.add('hidden');
    els.playerLikeBtn.classList.add('hidden');
    els.playerLikeBtn.classList.remove('liked');
    if (els.playerAddPlBtn) els.playerAddPlBtn.classList.add('hidden');
    updateVideoQuickButton();
    return;
  }

  els.playerTitle.textContent = tr.title;
  els.playerArtist.textContent = tr.artist;
  els.playerSourceTag.textContent = sourceLabel(tr.source_type);
  els.playerSourceTag.classList.remove('hidden');
  els.playerLikeBtn.classList.remove('hidden');
  els.playerLikeBtn.classList.toggle('liked', !!tr.is_liked);
  if (els.playerAddPlBtn) els.playerAddPlBtn.classList.remove('hidden');
  if (els.mobileSheetLikeBtn) els.mobileSheetLikeBtn.classList.toggle('liked', !!tr.is_liked);

  const cov = coverSrc(tr);
  if (cov) {
    els.playerCover.src = cov;
    els.playerCover.classList.remove('hidden');
    els.playerCoverFallback.classList.add('hidden');
    if (els.mobileSheetCover) els.mobileSheetCover.src = cov;
  } else {
    els.playerCover.classList.add('hidden');
    els.playerCoverFallback.classList.remove('hidden');
    if (els.mobileSheetCover) els.mobileSheetCover.removeAttribute('src');
  }
  if (els.mobileSheetTitle) els.mobileSheetTitle.textContent = tr.title;
  if (els.mobileSheetArtist) els.mobileSheetArtist.textContent = tr.artist;
  updateVideoQuickButton();
  updateLyricsToggleButtons();
}

function updateMediaSession(track) {
  if (window.AmorikNative || !('mediaSession' in navigator) || !track) return;
  const cov = coverSrc(track);
  try {
    navigator.mediaSession.metadata = new MediaMetadata({
      title: track.title,
      artist: track.artist,
      album: 'AmorikFM',
      artwork: cov ? [{ src: new URL(cov, location.origin).href }] : [],
    });
    navigator.mediaSession.setActionHandler('play', () => els.audioPlayer.play());
    navigator.mediaSession.setActionHandler('pause', () => els.audioPlayer.pause());
    navigator.mediaSession.setActionHandler('previoustrack', () => playPrev());
    navigator.mediaSession.setActionHandler('nexttrack', () => playNext(true));
  } catch {}
}

function addToQueue(track, playNextFlag = false) {
  if (!track) return;
  if (!state.player.currentTrack) {
    setQueueAndPlay([track], 0);
    return;
  }
  state.player.queue.push(track);
  const newIdx = state.player.queue.length - 1;
  if (playNextFlag) {
    state.player.order.splice(state.player.cursor + 1, 0, newIdx);
    toast(`Следующий трек: ${track.title}`, 'ok');
  } else {
    state.player.order.push(newIdx);
    toast(`Добавлено в очередь: ${track.title}`, 'ok');
  }
  renderQueueDrawer();
  syncNativeIosQueue(false);
}

function renderQueueDrawer() {
  const cur = state.player.currentTrack;
  if (cur) {
    const cov = coverSrc(cur);
    els.queueNowPlaying.innerHTML = `
      ${cov ? `<img src="${esc(cov)}" alt="" />` : '<div style="width:48px;height:48px;border-radius:6px;background:var(--bg-active)"></div>'}
      <div class="queue-item-text">
        <div class="queue-item-title">${esc(cur.title)}</div>
        <div class="queue-item-artist">${esc(cur.artist)}</div>
      </div>
      <button class="icon-btn" id="queueNowAddPlBtn" title="Добавить в плейлист">
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2"><line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/></svg>
      </button>
    `;
    const nowBtn = $('queueNowAddPlBtn');
    if (nowBtn) nowBtn.onclick = () => openAddToPlaylistModal(cur);
  } else {
    els.queueNowPlaying.innerHTML = '<div class="queue-item-artist">Сейчас ничего не играет</div>';
  }

  const upcoming = state.player.order.slice(state.player.cursor + 1);
  if (!upcoming.length) {
    els.queueList.innerHTML = '<div style="color:var(--text-secondary);font-size:13px;padding:12px 4px">Очередь пуста</div>';
    return;
  }
  const shown = upcoming.slice(0, 100);
  const moreCount = upcoming.length - shown.length;
  els.queueList.innerHTML = shown
    .map((qIdx, offset) => {
      const t = state.player.queue[qIdx];
      if (!t) return '';
      const cov = coverSrc(t);
      const pos = state.player.cursor + 1 + offset;
      return `
        <div class="queue-item" data-qpos="${pos}">
          ${cov ? `<img src="${esc(cov)}" alt="" />` : '<div style="width:38px;height:38px;border-radius:5px;background:var(--bg-active)"></div>'}
          <div class="queue-item-text">
            <div class="queue-item-title">${esc(t.title)}</div>
            <div class="queue-item-artist">${esc(t.artist)}</div>
          </div>
          <button class="icon-btn" data-qaddpl="${pos}" title="Добавить в плейлист">
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2"><line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/></svg>
          </button>
        </div>
      `;
    })
    .join('') + (moreCount > 0
      ? `<div style="color:var(--text-secondary);font-size:12px;padding:10px 8px;text-align:center">и ещё ${moreCount} треков в очереди</div>`
      : '');

  els.queueList.querySelectorAll('[data-qaddpl]').forEach((btn) => {
    btn.onclick = (e) => {
      e.stopPropagation();
      const pos = Number(btn.dataset.qaddpl);
      const t = state.player.queue[state.player.order[pos]];
      if (t) openAddToPlaylistModal(t);
    };
  });

  els.queueList.querySelectorAll('.queue-item').forEach((item) => {
    item.onclick = () => {
      state.player.cursor = Number(item.dataset.qpos);
      playCurrentCursor();
    };
  });
}

function extEntryToPlayerTrack(item) {
  return {
    id: null,
    isExternal: true,
    rawEntry: item,
    title: item.title || 'Трек',
    artist: item.artist || 'Исполнитель',
    duration_ms: item.duration_ms || 0,
    source_type: item.platform || 'youtube',
    source_url: item.source_url || '',
    source_id: item.source_id || '',
    source_title: item.source_title || item.title || '',
    cover_url: extThumbSrc(item.thumbnail),
    cover_remote_url: item.thumbnail || null,
    stream_url: `/api/media/stream-external?url=${encodeURIComponent(item.source_url || '')}&title=${encodeURIComponent(item.title || '')}&artist=${encodeURIComponent(item.artist || '')}`,
    is_liked: false,
    is_cached: false,
  };
}

function playExternalItem(items, idx) {
  const clicked = items[idx];
  if (!clicked || !clicked.source_url) {
    toast('Ссылка трека недоступна', 'err');
    return;
  }
  const cur = state.player.currentTrack;
  if (cur && cur.isExternal && cur.source_url === clicked.source_url) {
    togglePlayPause();
    return;
  }
  const playable = items.filter((x) => !!x.source_url);
  const startIdx = Math.max(0, playable.findIndex((x) => x.source_url === clicked.source_url));
  const tracks = playable.map(extEntryToPlayerTrack);
  setQueueAndPlay(tracks, startIdx, { view: 'external', playlistId: null });
}

// =========================================================================
// Playlists & Views
// =========================================================================

async function loadPlaylists() {
  const list = await api('/api/playlists');
  state.playlists = Array.isArray(list) ? list : [];
  if (!state.activePlaylistId && state.playlists.length) {
    const pinned = state.playlists.find((p) => p.is_pinned) || state.playlists[0];
    state.activePlaylistId = pinned.id;
  }
  renderSidebarPlaylists();
}

function renderSidebarPlaylists() {
  els.playlistSidebarList.innerHTML = state.playlists
    .map((pl) => {
      const active = state.activeView === 'playlist' && state.activePlaylistId === pl.id;
      const cov = pl.cover_url || '';
      const isAlbum = pl.kind === 'album';
      const fallbackIcon = isAlbum
        ? `<svg width="20" height="20" viewBox="0 0 24 24" fill="currentColor"><path d="M12 2a10 10 0 1 0 10 10A10 10 0 0 0 12 2zm0 14.5a4.5 4.5 0 1 1 0-9 4.5 4.5 0 0 1 0 9z"/></svg>`
        : `<svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/></svg>`;
      return `
        <button class="sidebar-playlist-item ${active ? 'active' : ''}" data-pl-id="${pl.id}">
          ${cov
            ? `<img class="sidebar-pl-cover" src="${esc(cov)}" alt="" />`
            : `<div class="sidebar-pl-cover">${fallbackIcon}</div>`
          }
          <div class="sidebar-pl-meta">
            <div class="sidebar-pl-name">${esc(pl.name)}</div>
            <div class="sidebar-pl-sub">${isAlbum ? 'Альбом · ' : ''}${pluralTracks(pl.track_count)} · ${esc(pl.author)}</div>
          </div>
        </button>
      `;
    })
    .join('');

  els.playlistSidebarList.querySelectorAll('.sidebar-playlist-item').forEach((btn) => {
    const id = Number(btn.dataset.plId);
    btn.onclick = () => switchView('playlist', id);
    btn.oncontextmenu = (e) => {
      e.preventDefault();
      const pl = state.playlists.find((p) => p.id === id);
      if (pl) openPlaylistContextMenu(pl, e.clientX, e.clientY);
    };
  });
}

function getViewSortMode(viewKey) {
  return state.sortModes[viewKey] || 'custom';
}

function setViewSortMode(viewKey, mode) {
  state.sortModes[viewKey] = mode || 'custom';
  try {
    localStorage.setItem('amorik_sort_modes', JSON.stringify(state.sortModes));
  } catch {}
}

function nextSortModeForColumn(curMode, col) {
  if (col === 'added') {
    if (curMode === 'added_desc') return 'added_asc';
    if (curMode === 'added_asc') return 'custom';
    return 'added_desc';
  }
  if (col === 'title') {
    if (curMode === 'title_asc') return 'title_desc';
    if (curMode === 'title_desc') return 'artist_asc';
    if (curMode === 'artist_asc') return 'artist_desc';
    if (curMode === 'artist_desc') return 'custom';
    return 'title_asc';
  }
  if (col === 'source') {
    if (curMode === 'source') return 'source_desc';
    if (curMode === 'source_desc') return 'custom';
    return 'source';
  }
  if (col === 'duration') {
    if (curMode === 'duration_desc') return 'duration_asc';
    if (curMode === 'duration_asc') return 'custom';
    return 'duration_desc';
  }
  return 'custom';
}

function sortTracksList(tracks, mode) {
  const list = Array.isArray(tracks) ? tracks.slice() : [];
  if (!mode || mode === 'custom') return list;
  const cmpStr = (a, b) => String(a || '').localeCompare(String(b || ''), ['ru', 'en'], { sensitivity: 'base', numeric: true });
  const addedTime = (t) => {
    const ms = Date.parse(t.added_at || '');
    return Number.isFinite(ms) ? ms : (t.id || 0);
  };
  list.sort((a, b) => {
    if (mode === 'added_desc') return addedTime(b) - addedTime(a) || (b.id - a.id);
    if (mode === 'added_asc') return addedTime(a) - addedTime(b) || (a.id - b.id);
    if (mode === 'title_asc') return cmpStr(a.title, b.title) || cmpStr(a.artist, b.artist);
    if (mode === 'title_desc') return cmpStr(b.title, a.title) || cmpStr(b.artist, a.artist);
    if (mode === 'artist_asc') return cmpStr(a.artist, b.artist) || cmpStr(a.title, b.title);
    if (mode === 'artist_desc') return cmpStr(b.artist, a.artist) || cmpStr(b.title, a.title);
    if (mode === 'duration_desc') return (b.duration_ms || 0) - (a.duration_ms || 0) || cmpStr(a.title, b.title);
    if (mode === 'duration_asc') return (a.duration_ms || 0) - (b.duration_ms || 0) || cmpStr(a.title, b.title);
    if (mode === 'source') return cmpStr(sourceLabel(a.source_type), sourceLabel(b.source_type)) || cmpStr(a.title, b.title);
    if (mode === 'source_desc') return cmpStr(sourceLabel(b.source_type), sourceLabel(a.source_type)) || cmpStr(a.title, b.title);
    return 0;
  });
  return list;
}

function updateLyricsToggleButtons() {
  const active = state.activeView === 'lyrics';
  if (els.lyricsToggleBtn) els.lyricsToggleBtn.classList.toggle('active', active);
  if (els.mobileBarLyricsBtn) els.mobileBarLyricsBtn.classList.toggle('active', active);
  if (els.mobileSheetLyricsBtn) els.mobileSheetLyricsBtn.classList.toggle('active', active || !!state.lyrics.mobileOpen);
}

function updateNavActive() {
  els.navHomeBtn.classList.toggle('active', state.activeView === 'playlist');
  els.navFeedBtn.classList.toggle('active', state.activeView === 'feed');
  els.navDiscoverBtn.classList.toggle('active', state.activeView === 'discover');
  if (els.navAlbumsBtn) els.navAlbumsBtn.classList.toggle('active', state.activeView === 'albums');
  if (els.navImportBtn) els.navImportBtn.classList.toggle('active', state.activeView === 'import');
  els.navLikedBtn.classList.toggle('active', state.activeView === 'liked');
  els.navAllBtn.classList.toggle('active', state.activeView === 'all');

  document.querySelectorAll('.mobile-nav-btn[data-mnav]').forEach((btn) => {
    const target = btn.dataset.mnav;
    const isActive = target === state.activeView
      || (target === 'playlist' && state.activeView === 'all')
      || (target === 'playlists' && state.activeView === 'albums');
    btn.classList.toggle('active', isActive);
  });
  const qsWrap = document.querySelector('.quick-search-wrap');
  if (qsWrap) {
    const showFilter = ['playlist', 'playlists', 'albums', 'liked', 'all'].includes(state.activeView);
    qsWrap.classList.toggle('hidden', !showFilter);
  }
  if (els.viewContent) {
    els.viewContent.classList.toggle('is-lyrics-view', state.activeView === 'lyrics');
  }
  updateLyricsToggleButtons();
  renderSidebarPlaylists();
}

async function switchView(view, playlistId = null, pushHist = true) {
  if (pushHist && (view !== state.activeView || (view === 'playlist' && playlistId !== null && playlistId !== state.activePlaylistId))) {
    state.navHistory.push({ view: state.activeView, playlistId: state.activePlaylistId });
    if (state.navHistory.length > 25) state.navHistory.shift();
  }
  const prevKey = getViewStateKey(state.activeView, state.activePlaylistId);
  if (els.viewContent) state.viewScrolls[prevKey] = els.viewContent.scrollTop || 0;
  state.filterQueries[prevKey] = state.filterQuery || '';

  state.activeView = view;
  if (playlistId !== null) state.activePlaylistId = playlistId;
  const nextKey = getViewStateKey(view, state.activePlaylistId);
  state.filterQuery = state.filterQueries[nextKey] || '';
  if (els.globalFilterInput) els.globalFilterInput.value = state.filterQuery;
  if (els.clearGlobalSearchBtn) els.clearGlobalSearchBtn.classList.toggle('hidden', !state.filterQuery);
  try {
    localStorage.setItem('amorik_last_nav', JSON.stringify({ view, playlistId: state.activePlaylistId }));
  } catch {}
  updateNavActive();
  renderGlobalJobDock();
  await reloadCurrentView();
  requestAnimationFrame(() => {
    if (els.viewContent) {
      els.viewContent.scrollTop = state.viewScrolls[nextKey] || 0;
    }
  });
}

function getViewStateKey(view = state.activeView, playlistId = state.activePlaylistId) {
  return view === 'playlist' ? `playlist:${playlistId ?? 'default'}` : String(view || 'playlist');
}

async function reloadCurrentView() {
  const v = state.activeView;
  if (v === 'playlist') {
    await renderPlaylistView();
  } else if (v === 'playlists') {
    await renderPlaylistsCatalogView();
  } else if (v === 'albums') {
    await renderAlbumsView();
  } else if (v === 'liked') {
    await renderCollectionView(true);
  } else if (v === 'all') {
    await renderCollectionView(false);
  } else if (v === 'feed') {
    await renderFeedView();
  } else if (v === 'discover') {
    renderDiscoverView();
  } else if (v === 'import') {
    renderImportView();
  } else if (v === 'lyrics') {
    await renderLyricsMainView();
  }
}

async function renderAlbumsView() {
  await loadPlaylists().catch(() => {});
  const q = state.filterQuery.trim().toLowerCase();
  const albumsAll = state.playlists.filter((p) => p.kind === 'album');
  const albums = q
    ? albumsAll.filter((p) => `${p.name} ${p.author} ${p.release_year || ''}`.toLowerCase().includes(q))
    : albumsAll;

  els.viewContent.innerHTML = `
    <div class="pl-catalog-wrap">
      <div class="pl-catalog-header">
        <div>
          <h1>Альбомы</h1>
          <p class="pl-catalog-sub">${albums.length ? `${albums.length} · сохранённые релизы` : 'Добавляйте альбомы из Поиска или по ссылке Spotify / Яндекс / Apple Music'}</p>
        </div>
        <div class="pl-catalog-actions">
          <button class="pill-secondary" id="albSearchBtn">Поиск альбомов</button>
          <button class="pill-secondary" id="albImportBtn">По ссылке</button>
          <button class="pill-cta" id="albCreateBtn">+ Создать альбом</button>
        </div>
      </div>
      ${albums.length ? `
        <div class="album-grid">
          ${albums.map((alb) => `
            <div class="album-card" data-open-alb="${alb.id}">
              <div class="album-card-cover-wrap">
                ${alb.cover_url
                  ? `<img src="${esc(alb.cover_url)}" loading="lazy" alt="" />`
                  : `<svg width="46" height="46" viewBox="0 0 24 24" fill="currentColor"><path d="M12 2a10 10 0 1 0 10 10A10 10 0 0 0 12 2zm0 14.5a4.5 4.5 0 1 1 0-9 4.5 4.5 0 0 1 0 9z"/></svg>`}
              </div>
              <div>
                <div class="album-card-title">${esc(alb.name)}</div>
                <div class="album-card-sub">${esc(alb.author)}${alb.release_year ? ` · ${esc(alb.release_year)}` : ''}</div>
              </div>
              <div class="album-card-actions">
                <button class="pill-cta" data-alb-play="${alb.id}" style="padding:6px 12px;font-size:12px;flex:1;justify-content:center">Слушать</button>
                <button class="pill-secondary" data-alb-share="${alb.id}" style="padding:6px 10px;font-size:12px" title="Поделиться">QR</button>
              </div>
            </div>
          `).join('')}
        </div>
      ` : `
        <div class="empty-state" style="margin-top:20px">
          <h3>Альбомов пока нет</h3>
          <p style="margin-bottom:16px">Найдите любимый альбом через Поиск (вкладка «Альбомы») или импортируйте ссылку из Spotify / Яндекс Музыки / Apple Music / YouTube Music.</p>
          <div style="display:flex;gap:10px;justify-content:center;flex-wrap:wrap">
            <button class="pill-cta" id="albEmptySearchBtn">Найти альбомы</button>
            <button class="pill-secondary" id="albEmptyCreateBtn">Создать вручную</button>
          </div>
        </div>
      `}
    </div>
  `;

  $('albSearchBtn').onclick = () => {
    state.search.mode = 'albums';
    switchView('discover');
  };
  $('albImportBtn').onclick = () => switchView('import');
  $('albCreateBtn').onclick = () => openCreatePlaylistModal('album');
  if ($('albEmptySearchBtn')) {
    $('albEmptySearchBtn').onclick = () => {
      state.search.mode = 'albums';
      switchView('discover');
    };
  }
  if ($('albEmptyCreateBtn')) {
    $('albEmptyCreateBtn').onclick = () => openCreatePlaylistModal('album');
  }

  els.viewContent.querySelectorAll('[data-open-alb]').forEach((card) => {
    card.onclick = (e) => {
      if (e.target && e.target.closest('button')) return;
      switchView('playlist', Number(card.dataset.openAlb));
    };
  });
  els.viewContent.querySelectorAll('[data-alb-play]').forEach((btn) => {
    btn.onclick = async (e) => {
      e.stopPropagation();
      const id = Number(btn.dataset.albPlay);
      const pl = await api(`/api/playlists/${id}`).catch(() => null);
      if (pl && pl.tracks && pl.tracks.length) {
        setQueueAndPlay(pl.tracks, 0, { view: 'playlist', playlistId: pl.id });
      } else {
        switchView('playlist', id);
      }
    };
  });
  els.viewContent.querySelectorAll('[data-alb-share]').forEach((btn) => {
    btn.onclick = async (e) => {
      e.stopPropagation();
      const pl = await api(`/api/playlists/${Number(btn.dataset.albShare)}`).catch(() => null);
      if (pl) openShareModal({ type: 'playlist', playlist: pl });
    };
  });
}

async function renderPlaylistsCatalogView() {
  await loadPlaylists().catch(() => {});
  const q = state.filterQuery.trim().toLowerCase();
  const list = q
    ? state.playlists.filter((p) => `${p.name} ${p.author}`.toLowerCase().includes(q))
    : state.playlists;

  const quickCollectionsHtml = !q ? `
    <div class="pl-catalog-card" data-cat-special="liked">
      <div class="pl-catalog-cover" style="background:linear-gradient(135deg,#00e5a3,#0d9488);color:#081214">
        <svg width="24" height="24" viewBox="0 0 24 24" fill="currentColor"><path d="M12 21.35l-1.45-1.32C5.4 15.36 2 12.28 2 8.5 2 5.42 4.42 3 7.5 3c1.74 0 3.41.81 4.5 2.09C13.09 3.81 14.76 3 16.5 3 19.58 3 22 5.42 22 8.5c0 3.78-3.4 6.86-8.55 11.54L12 21.35z"/></svg>
      </div>
      <div class="pl-catalog-meta">
        <div class="pl-catalog-title">Любимые треки</div>
        <div class="pl-catalog-info">Быстрый доступ к понравившимся</div>
      </div>
    </div>
    <div class="pl-catalog-card" data-cat-special="albums">
      <div class="pl-catalog-cover" style="background:linear-gradient(135deg,#6366f1,#a855f7);color:#ffffff">
        <svg width="24" height="24" viewBox="0 0 24 24" fill="currentColor"><path d="M12 2a10 10 0 1 0 10 10A10 10 0 0 0 12 2zm0 14.5a4.5 4.5 0 1 1 0-9 4.5 4.5 0 0 1 0 9z"/></svg>
      </div>
      <div class="pl-catalog-meta">
        <div class="pl-catalog-title">Альбомы (${state.playlists.filter((p) => p.kind === 'album').length})</div>
        <div class="pl-catalog-info">Сохранённые релизы и дискографии</div>
      </div>
    </div>
    <div class="pl-catalog-card" data-cat-special="all">
      <div class="pl-catalog-cover">
        <svg width="24" height="24" viewBox="0 0 24 24" fill="currentColor"><path d="M12 3v10.55A4 4 0 1 0 14 17V7h4V3h-6z"/></svg>
      </div>
      <div class="pl-catalog-meta">
        <div class="pl-catalog-title">Все треки</div>
        <div class="pl-catalog-info">Вся библиотека AmorikFM</div>
      </div>
    </div>
  ` : '';

  if (!list.length && q) {
    els.viewContent.innerHTML = `
      <div class="pl-catalog-wrap">
        <div class="pl-catalog-header">
          <h1>Плейлисты</h1>
          <div style="display:flex;gap:8px;flex-wrap:wrap">
            <button class="pill-secondary" id="catImportBtn">+ Импорт</button>
            <button class="pill-cta" id="catCreatePlBtn">Создать</button>
          </div>
        </div>
        <div class="empty-state">
          <h3>Ничего не найдено</h3>
          <p>Попробуйте другой запрос.</p>
        </div>
      </div>
    `;
    $('catCreatePlBtn').onclick = openCreatePlaylistModal;
    $('catImportBtn').onclick = () => switchView('import');
    return;
  }

  els.viewContent.innerHTML = `
    <div class="pl-catalog-wrap">
      <div class="pl-catalog-header">
        <div>
          <h1>Мои плейлисты</h1>
          <p class="pl-catalog-sub">${list.length} · выберите плейлист</p>
        </div>
        <div class="pl-catalog-actions">
          <button class="pill-secondary" id="catImportBtn">+ Импорт</button>
          <button class="pill-cta" id="catCreatePlBtn">Создать</button>
        </div>
      </div>
      <div class="pl-catalog-grid">
        ${quickCollectionsHtml}
        ${list.map((pl) => {
          const active = pl.id === state.activePlaylistId;
          const cov = pl.cover_url || '';
          return `
            <div class="pl-catalog-card ${active ? 'active' : ''}" data-cat-pl="${pl.id}">
              <div class="pl-catalog-cover">
                ${cov
                  ? `<img src="${esc(cov)}" loading="lazy" alt="" />`
                  : `<svg width="28" height="28" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/></svg>`
                }
              </div>
              <div class="pl-catalog-meta">
                <div class="pl-catalog-title">${esc(pl.name)}</div>
                <div class="pl-catalog-info">${pluralTracks(pl.track_count)} · Офлайн ${pl.cached_count}/${pl.track_count}</div>
              </div>
              <button class="icon-btn pl-catalog-more" data-cat-more="${pl.id}" title="Действия">
                <svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor"><circle cx="12" cy="5" r="2"/><circle cx="12" cy="12" r="2"/><circle cx="12" cy="19" r="2"/></svg>
              </button>
            </div>
          `;
        }).join('')}
      </div>
      ${!list.length ? `
        <div class="empty-state" style="margin-top:16px">
          <h3>Плейлистов пока нет</h3>
          <p>Создайте первый плейлист, найдите треки в поиске или импортируйте по ссылке.</p>
        </div>
      ` : ''}
    </div>
  `;

  $('catCreatePlBtn').onclick = openCreatePlaylistModal;
  $('catImportBtn').onclick = () => switchView('import');
  els.viewContent.querySelectorAll('[data-cat-special]').forEach((card) => {
    card.onclick = () => switchView(card.dataset.catSpecial);
  });
  els.viewContent.querySelectorAll('[data-cat-pl]').forEach((card) => {
    const id = Number(card.dataset.catPl);
    card.onclick = () => switchView('playlist', id);
  });
  els.viewContent.querySelectorAll('[data-cat-more]').forEach((btn) => {
    btn.onclick = (e) => {
      e.stopPropagation();
      const id = Number(btn.dataset.catMore);
      const pl = state.playlists.find((p) => p.id === id);
      if (pl) {
        const rect = btn.getBoundingClientRect();
        openPlaylistContextMenu(pl, rect.left - 140, rect.bottom + 6);
      }
    };
  });
}

async function renderPlaylistView() {
  if (!state.activePlaylistId) {
    if (!state.playlists.length) {
      els.viewContent.innerHTML = `
        <div class="empty-state" style="max-width:560px;margin:40px auto">
          <h3>Добро пожаловать в AmorikFM</h3>
          <p style="margin-bottom:20px;line-height:1.55">
            Медиатека пока пуста. Создайте плейлист, найдите треки на YouTube и SoundCloud, вставьте ссылку Spotify или Яндекс Музыки, либо загрузите файл переноса.
          </p>
          <div style="display:flex;gap:10px;justify-content:center;flex-wrap:wrap">
            <button class="pill-cta" id="emptyCreatePlBtn">Создать плейлист</button>
            <button class="pill-secondary" id="emptyDiscoverBtn">Найти музыку</button>
            <button class="pill-secondary" id="emptyImportProfileBtn">Загрузить профиль JSON</button>
          </div>
        </div>
      `;
      $('emptyCreatePlBtn').onclick = openCreatePlaylistModal;
      $('emptyDiscoverBtn').onclick = () => switchView('discover');
      $('emptyImportProfileBtn').onclick = openTransferModal;
      return;
    }
    state.activePlaylistId = state.playlists[0].id;
  }

  const pl = await api(`/api/playlists/${state.activePlaylistId}`);
  state.activePlaylist = pl;
  const allTracks = pl.tracks || [];
  const q = state.filterQuery.trim().toLowerCase();
  const baseFiltered = q
    ? allTracks.filter((t) =>
        `${t.title} ${t.artist}`.toLowerCase().includes(q)
      )
    : allTracks;
  const sortKey = getViewSortMode(getViewStateKey('playlist', pl.id));
  const filtered = sortTracksList(baseFiltered, sortKey);
  state.tracksList = filtered;

  const cov = pl.cover_url || '';
  const allCached = pl.track_count > 0 && pl.cached_count >= pl.track_count;
  const cleanDesc = sanitizePlaylistDesc(pl.description);
  const plIsPlaying = state.player.playing && isActivePlaylistLoaded(pl.id, allTracks);
  const isAlbum = pl.kind === 'album';

  els.viewContent.innerHTML = `
    <section class="hero-header">
      <div class="hero-cover-wrap" id="heroCoverTap">
        ${cov
          ? `<img src="${esc(cov)}" alt="" />`
          : `<div class="liked-hero-cover"><svg width="64" height="64" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/></svg></div>`
        }
        <div class="hero-cover-overlay">
          <svg width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M23 19a2 2 0 0 1-2 2H3a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4l2-3h6l2 3h4a2 2 0 0 1 2 2z"/><circle cx="12" cy="13" r="4"/></svg>
          <span>Сменить обложку</span>
        </div>
      </div>
      <div class="hero-info">
        <div class="hero-type">${isAlbum ? 'Альбом' : 'Плейлист'}</div>
        <h1 class="hero-title">${esc(pl.name)}</h1>
        ${cleanDesc ? `<p style="color:var(--text-secondary);font-size:14px;margin-bottom:10px">${esc(cleanDesc)}</p>` : ''}
        <div class="hero-meta">
          <strong>${esc(pl.author)}</strong>
          ${pl.release_year ? `<span class="hero-dot">·</span><span>${esc(pl.release_year)}</span>` : ''}
          <span class="hero-dot">·</span>
          <span>${pluralTracks(pl.track_count)}</span>
          <span class="hero-dot">·</span>
          <span>${fmtTotalDuration(pl.total_duration_ms)}</span>
          <span class="hero-dot">·</span>
          <span>Офлайн: ${pl.cached_count} из ${pl.track_count}</span>
        </div>
      </div>
    </section>

    <section class="action-bar">
      <div class="action-bar-left">
        <button class="big-play-btn ${plIsPlaying ? 'is-playing' : ''}" id="plPlayBtn" title="${plIsPlaying ? 'Пауза' : 'Слушать'}">
          ${bigPlaySvgHtml(plIsPlaying)}
        </button>
        <button class="pill-secondary" id="plShuffleBtn">Перемешать</button>
        <button class="pill-secondary" id="plAddTrackBtn">Добавить трек</button>
        <button class="pill-secondary ${allCached ? 'active-accent' : ''}" id="plDownloadAllBtn">
          ${allCached ? (isAlbum ? 'Альбом скачан' : 'Плейлист скачан') : (isAlbum ? 'Скачать альбом' : 'Скачать плейлист')}
        </button>
      </div>
      <div class="action-bar-right">
        <button class="pill-secondary" id="plShareBtn">Поделиться</button>
        <button class="pill-secondary" id="plEditBtn">Изменить</button>
        <button class="pill-secondary pill-danger" id="plDeleteBtn">Удалить</button>
      </div>
    </section>

    ${renderBatchBannerHtml()}

    <section class="track-table-wrap">
      ${filtered.length ? renderTrackTableHtml(filtered, !q && sortKey === 'custom', sortKey) : '<div class="empty-state"><h3>Нет треков</h3><p>Добавьте треки из поиска, ленты или импортируйте по ссылке.</p></div>'}
    </section>

    <section class="pl-recs-section" id="plRecsSection">
      <div class="pl-recs-head">
        <div>
          <div class="pl-recs-title">Рекомендации на основе ${isAlbum ? 'альбома' : 'плейлиста'}</div>
          <div class="pl-recs-sub">Похожие треки — автоматически продолжат играть, когда закончатся основные</div>
        </div>
        <button class="pill-secondary" id="plRecsRefreshBtn">Обновить</button>
      </div>
      <div class="pl-recs-list" id="plRecsList">
        <div style="color:var(--text-secondary);font-size:13px;padding:10px 0">Подбираем похожие треки...</div>
      </div>
    </section>
  `;

  $('heroCoverTap').onclick = () => {
    state.coverTargetPlaylistId = pl.id;
    els.playlistCoverInput.click();
  };
  $('plPlayBtn').onclick = () => {
    if (isActivePlaylistLoaded(pl.id, allTracks)) {
      togglePlayPause();
    } else {
      setQueueAndPlay(filtered.length ? filtered : allTracks, 0, { view: 'playlist', playlistId: pl.id });
    }
  };
  $('plShuffleBtn').onclick = () => {
    state.player.shuffle = true;
    els.shuffleBtn.classList.add('active');
    if (els.mShuffleBtn) els.mShuffleBtn.classList.add('active');
    setQueueAndPlay(filtered.length ? filtered : allTracks, Math.floor(Math.random() * Math.max(1, (filtered.length || allTracks.length))), { view: 'playlist', playlistId: pl.id });
  };
  $('plAddTrackBtn').onclick = () => switchView('discover');
  $('plDownloadAllBtn').onclick = () => startPlaylistDownload(pl.id);
  $('plShareBtn').onclick = () => openShareModal({ type: 'playlist', playlist: pl });
  $('plEditBtn').onclick = () => openEditPlaylistModal(pl);
  const delBtn = $('plDeleteBtn');
  if (delBtn) {
    delBtn.onclick = () => openConfirmDeletePlaylistModal(pl);
  }
  const refBtn = $('plRecsRefreshBtn');
  if (refBtn) {
    refBtn.onclick = () => loadPlaylistRecommendations(pl.id, true);
  }

  bindTrackTableEvents(filtered, !q && sortKey === 'custom', pl.id, {
    viewKey: getViewStateKey('playlist', pl.id),
    onSort: () => renderPlaylistView(),
  });
  updatePlayButtons();
  loadPlaylistRecommendations(pl.id, false);
}

async function loadPlaylistRecommendations(playlistId, refresh = false) {
  const listEl = $('plRecsList');
  if (!listEl) return;
  const cached = state.playlistRecs[playlistId];
  if (!refresh && cached && Array.isArray(cached.items) && cached.items.length) {
    renderPlaylistRecommendationsList(playlistId, cached.items);
    return;
  }
  const nextOff = refresh && cached ? ((cached.offset || 0) + 1) : 0;
  listEl.innerHTML = '<div style="color:var(--text-secondary);font-size:13px;padding:10px 0">Подбираем похожие треки...</div>';
  try {
    const res = await api(`/api/playlists/${playlistId}/recommendations?offset=${nextOff}&limit=10`);
    const items = Array.isArray(res.items) ? res.items : [];
    state.playlistRecs[playlistId] = { items, offset: nextOff };
    if (state.activeView === 'playlist' && state.activePlaylistId === playlistId) {
      renderPlaylistRecommendationsList(playlistId, items);
    }
    if (useNativeIosAudio() && state.player.sourcePlaylistId === playlistId) {
      syncNativeIosQueue(false);
    }
  } catch {
    const curEl = $('plRecsList');
    if (curEl) curEl.innerHTML = '<div style="color:var(--text-muted);font-size:13px;padding:8px 0">Не удалось загрузить рекомендации сейчас</div>';
  }
}

function renderPlaylistRecommendationsList(playlistId, items) {
  const box = $('plRecsList');
  if (!box) return;
  if (!items || !items.length) {
    box.innerHTML = '<div style="color:var(--text-muted);font-size:13px;padding:8px 0">Рекомендации пока не найдены — попробуйте «Обновить»</div>';
    return;
  }
  box.innerHTML = items.map((item, idx) => {
    const thumb = extThumbSrc(item.thumbnail);
    return `
      <div class="search-result-card" data-rec-idx="${idx}">
        ${thumb ? `<img class="result-thumb" src="${esc(thumb)}" loading="lazy" alt="" />` : '<div class="result-thumb"></div>'}
        <div class="result-meta">
          <div class="result-title">${esc(item.title)}</div>
          <div class="result-sub">
            <span>${esc(item.artist)}</span>
            <span>·</span>
            <span>${fmtMs(item.duration_ms)}</span>
            ${sourceBadge(item.platform)}
          </div>
        </div>
        <div class="result-actions">
          <button class="icon-btn" data-rec-play="${idx}" title="Воспроизвести">
            <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor"><polygon points="6,4 20,12 6,20"/></svg>
          </button>
          <button class="pill-secondary" data-rec-add="${idx}">+ Добавить</button>
        </div>
      </div>
    `;
  }).join('');

  box.querySelectorAll('.search-result-card[data-rec-idx]').forEach((card) => {
    card.onclick = (e) => {
      if (e.target && e.target.closest('button')) return;
      playExternalItem(items, Number(card.dataset.recIdx));
    };
  });
  box.querySelectorAll('[data-rec-play]').forEach((btn) => {
    btn.onclick = (e) => {
      e.stopPropagation();
      playExternalItem(items, Number(btn.dataset.recPlay));
    };
  });
  box.querySelectorAll('[data-rec-add]').forEach((btn) => {
    btn.onclick = async (e) => {
      e.stopPropagation();
      const idx = Number(btn.dataset.recAdd);
      const item = items[idx];
      if (!item) return;
      btn.disabled = true;
      btn.textContent = '...';
      try {
        await addTrackPayloadToPlaylist(playlistId, state.activePlaylist ? state.activePlaylist.name : 'Плейлист', item);
        items.splice(idx, 1);
        await loadPlaylists();
        if (state.activeView === 'playlist' && state.activePlaylistId === playlistId) {
          await renderPlaylistView();
        }
      } catch (err) {
        btn.disabled = false;
        btn.textContent = '+ Добавить';
        toast(err.message || 'Не удалось добавить трек', 'err');
      }
    };
  });
}

async function renderCollectionView(likedOnly) {
  const tracks = await api(`/api/tracks?liked=${likedOnly ? 'true' : 'false'}&q=${encodeURIComponent(state.filterQuery)}`);
  const colKey = getViewStateKey(likedOnly ? 'liked' : 'all', null);
  const sortKey = getViewSortMode(colKey);
  state.tracksList = sortTracksList(Array.isArray(tracks) ? tracks : [], sortKey);
  const totalMs = state.tracksList.reduce((acc, t) => acc + (t.duration_ms || 0), 0);

  els.viewContent.innerHTML = `
    <section class="hero-header">
      <div class="hero-cover-wrap">
        <div class="liked-hero-cover">
          ${likedOnly
            ? '<svg width="72" height="72" viewBox="0 0 24 24" fill="currentColor"><path d="M12 21.35l-1.45-1.32C5.4 15.36 2 12.28 2 8.5 2 5.42 4.42 3 7.5 3c1.74 0 3.41.81 4.5 2.09C13.09 3.81 14.76 3 16.5 3 19.58 3 22 5.42 22 8.5c0 3.78-3.4 6.86-8.55 11.54L12 21.35z"/></svg>'
            : '<svg width="72" height="72" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><line x1="8" y1="6" x2="21" y2="6"/><line x1="8" y1="12" x2="21" y2="12"/><line x1="8" y1="18" x2="21" y2="18"/><line x1="3" y1="6" x2="3.01" y2="6"/><line x1="3" y1="12" x2="3.01" y2="12"/><line x1="3" y1="18" x2="3.01" y2="18"/></svg>'
          }
        </div>
      </div>
      <div class="hero-info">
        <div class="hero-type">Коллекция</div>
        <h1 class="hero-title">${likedOnly ? 'Любимые треки' : 'Все треки'}</h1>
        <div class="hero-meta">
          <span>${pluralTracks(state.tracksList.length)}</span>
          <span class="hero-dot">·</span>
          <span>${fmtTotalDuration(totalMs)}</span>
        </div>
      </div>
    </section>

    <section class="action-bar">
      <div class="action-bar-left">
        <button class="big-play-btn" id="colPlayBtn" title="Воспроизвести">
          <svg width="22" height="22" viewBox="0 0 24 24" fill="currentColor"><polygon points="6,4 20,12 6,20"/></svg>
        </button>
        <button class="pill-secondary" id="colShuffleBtn">Перемешать</button>
      </div>
    </section>

    <section class="track-table-wrap">
      ${state.tracksList.length ? renderTrackTableHtml(state.tracksList, false, sortKey) : '<div class="empty-state"><h3>Пусто</h3><p>Отметьте понравившиеся треки сердечком или добавьте музыку.</p></div>'}
    </section>
  `;

  $('colPlayBtn').onclick = () => {
    if (isActiveCollectionLoaded(state.activeView, state.tracksList)) {
      togglePlayPause();
    } else {
      setQueueAndPlay(state.tracksList, 0, { view: state.activeView, playlistId: null });
    }
  };
  $('colShuffleBtn').onclick = () => {
    state.player.shuffle = true;
    els.shuffleBtn.classList.add('active');
    if (els.mShuffleBtn) els.mShuffleBtn.classList.add('active');
    setQueueAndPlay(state.tracksList, 0, { view: state.activeView, playlistId: null });
  };

  bindTrackTableEvents(state.tracksList, false, null, {
    viewKey: colKey,
    onSort: () => renderCollectionView(likedOnly),
  });
  updatePlayButtons();
}

function renderImportProgressHtml() {
  const j = state.importJob;
  if (!j) return '';
  const pct = Math.max(0, Math.min(100, Number.isFinite(j.percent) ? j.percent : (j.total > 0 ? Math.round(((j.completed + j.failed) / j.total) * 100) : 10)));
  const cls = j.error ? 'is-error' : (j.done ? 'is-done' : '');
  const titleText = j.error ? 'Ошибка импорта' : (j.done ? 'Импорт завершён' : (j.label || 'Импорт по ссылке'));
  const subParts = [j.status_text || ''];
  if (j.current_track && !j.done) subParts.push(j.current_track);
  const sub = subParts.filter(Boolean).join(' · ');
  return `
    <div class="import-progress-card ${cls}">
      <div class="import-progress-top">
        <span class="import-progress-title">${esc(titleText)}</span>
        <div style="display:flex;align-items:center;gap:8px">
          <span class="import-progress-pct">${pct}%</span>
          ${j.done && j.playlist_id && !j.error ? '<button class="pill-cta" id="openImportedPlBtn" style="padding:5px 12px;font-size:12px">Открыть</button>' : ''}
          ${j.done ? '<button class="pill-secondary" id="dismissImportBtn" style="padding:5px 10px;font-size:12px">Скрыть</button>' : ''}
        </div>
      </div>
      <div class="batch-bar-track"><div class="batch-bar-fill" style="width:${pct}%"></div></div>
      ${sub ? `<div class="import-progress-sub">${esc(sub)}</div>` : ''}
    </div>
  `;
}

function bindImportProgressButtons(root = document) {
  const openBtn = root.querySelector ? root.querySelector('#openImportedPlBtn') : $('openImportedPlBtn');
  if (openBtn) {
    openBtn.onclick = () => {
      const plId = state.importJob && state.importJob.playlist_id;
      state.importJob = null;
      updateDiscoverImportUi();
      renderGlobalJobDock();
      if (plId) switchView('playlist', plId);
    };
  }
  const dismissBtn = root.querySelector ? root.querySelector('#dismissImportBtn') : $('dismissImportBtn');
  if (dismissBtn) {
    dismissBtn.onclick = () => {
      state.importJob = null;
      updateDiscoverImportUi();
      renderGlobalJobDock();
    };
  }
}

function updateDiscoverImportUi() {
  const wrap = $('importProgressWrap');
  if (wrap) {
    wrap.innerHTML = renderImportProgressHtml();
    bindImportProgressButtons(wrap);
  }
  const busy = !!(state.importJob && !state.importJob.done);
  const urlBtn = $('importUrlBtn');
  if (urlBtn) {
    urlBtn.disabled = busy;
    urlBtn.textContent = busy ? 'Импорт...' : 'Импортировать';
  }
  const textBtn = $('importTextBtn');
  if (textBtn) {
    textBtn.disabled = busy;
  }
}

function renderGlobalJobDock() {
  const dock = els.globalJobDock;
  if (!dock) return;
  const ij = state.importJob;
  if (ij && state.activeView !== 'import') {
    const pct = Math.max(0, Math.min(100, Number.isFinite(ij.percent) ? ij.percent : 10));
    const titleText = ij.error ? 'Ошибка импорта' : (ij.done ? 'Импорт завершён' : (ij.label || 'Импорт'));
    dock.classList.remove('hidden');
    dock.innerHTML = `
      <div style="min-width:170px;flex-shrink:0">
        <div style="font-size:13px;font-weight:700">${esc(titleText)} (${pct}%)</div>
        <div style="font-size:12px;color:var(--text-secondary);max-width:340px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${esc(ij.status_text || ij.current_track || '')}</div>
      </div>
      <div class="batch-bar-track"><div class="batch-bar-fill" style="width:${pct}%"></div></div>
      <div style="display:flex;gap:8px;flex-shrink:0">
        ${ij.done && ij.playlist_id && !ij.error ? '<button class="pill-cta" id="dockOpenImportedBtn" style="padding:6px 12px;font-size:12px">Открыть</button>' : '<button class="pill-secondary" id="dockGoDiscoverBtn" style="padding:6px 12px;font-size:12px">Подробнее</button>'}
        ${ij.done ? '<button class="pill-secondary" id="dockDismissBtn" style="padding:6px 10px;font-size:12px">×</button>' : ''}
      </div>
    `;
    const oBtn = $('dockOpenImportedBtn');
    if (oBtn) {
      oBtn.onclick = () => {
        const plId = ij.playlist_id;
        state.importJob = null;
        renderGlobalJobDock();
        if (plId) switchView('playlist', plId);
      };
    }
    const gBtn = $('dockGoDiscoverBtn');
    if (gBtn) gBtn.onclick = () => switchView('import');
    const dBtn = $('dockDismissBtn');
    if (dBtn) {
      dBtn.onclick = () => {
        state.importJob = null;
        renderGlobalJobDock();
      };
    }
    return;
  }

  const bj = state.batchJob;
  if (bj && !bj.done && state.activeView !== 'playlist') {
    const pct = bj.total > 0 ? Math.round(((bj.completed + bj.failed) / bj.total) * 100) : 100;
    dock.classList.remove('hidden');
    dock.innerHTML = `
      <div style="min-width:170px;flex-shrink:0">
        <div style="font-size:13px;font-weight:700">Скачивание: ${esc(bj.label)} (${pct}%)</div>
        <div style="font-size:12px;color:var(--text-secondary)">${bj.completed} из ${bj.total}${bj.current_track ? ` · ${esc(bj.current_track)}` : ''}</div>
      </div>
      <div class="batch-bar-track"><div class="batch-bar-fill" style="width:${pct}%"></div></div>
      <button class="pill-secondary" id="dockGoHomeBtn" style="padding:6px 12px;font-size:12px">К плейлисту</button>
    `;
    const hBtn = $('dockGoHomeBtn');
    if (hBtn) hBtn.onclick = () => switchView('playlist', state.activePlaylistId);
    return;
  }

  dock.classList.add('hidden');
  dock.innerHTML = '';
}

function pollImportJob(jobId) {
  if (state.importPollTimer) clearInterval(state.importPollTimer);
  const tick = async () => {
    try {
      const job = await api(`/api/jobs/${jobId}`);
      state.importJob = job;
      updateDiscoverImportUi();
      renderGlobalJobDock();
      if (job.done) {
        clearInterval(state.importPollTimer);
        state.importPollTimer = null;
        if (job.error) {
          toast(job.error, 'err');
          updateDiscoverImportUi();
          renderGlobalJobDock();
          return;
        }
        state.importForm.url = '';
        state.importForm.newName = '';
        state.importForm.text = '';
        state.importForm.textPlaylistName = '';
        if ($('importUrlInput')) $('importUrlInput').value = '';
        if ($('importNewNameInput')) $('importNewNameInput').value = '';
        if ($('importTextArea')) $('importTextArea').value = '';
        if ($('importTextPlaylistName')) $('importTextPlaylistName').value = '';
        await loadPlaylists();
        if (job.follow_up_job_id) {
          pollBatchJob(job.follow_up_job_id);
        }
        const count = job.completed || job.total || 0;
        toast(`Импортировано треков: ${count}`, 'ok');
        if (state.activeView === 'import' && job.playlist_id) {
          const targetPlId = job.playlist_id;
          state.importJob = null;
          renderGlobalJobDock();
          await switchView('playlist', targetPlId);
        } else if (state.activeView === 'playlists') {
          await renderPlaylistsCatalogView();
        } else if (state.activeView === 'playlist' && job.playlist_id && state.activePlaylistId === job.playlist_id) {
          await renderPlaylistView();
        }
      }
    } catch {
      clearInterval(state.importPollTimer);
      state.importPollTimer = null;
    }
  };
  tick();
  state.importPollTimer = setInterval(tick, 450);
}

function renderBatchBannerHtml() {
  const b = state.batchJob;
  if (!b) return '';
  const pct = b.total > 0 ? Math.round(((b.completed + b.failed) / b.total) * 100) : 100;
  return `
    <div class="batch-progress-banner">
      <div style="min-width:190px">
        <div style="font-size:13.5px;font-weight:700">${b.done ? 'Скачивание завершено' : `Скачивание: ${esc(b.label)}`}</div>
        <div style="font-size:12px;color:var(--text-secondary)">${b.completed} из ${b.total}${b.current_track ? ` · ${esc(b.current_track)}` : ''}</div>
      </div>
      <div class="batch-bar-track"><div class="batch-bar-fill" style="width:${pct}%"></div></div>
      ${b.done ? '<button class="pill-secondary" id="dismissBatchBtn">Скрыть</button>' : ''}
    </div>
  `;
}

async function startPlaylistDownload(playlistId) {
  try {
    const res = await api(`/api/playlists/${playlistId}/cache-all`, { method: 'POST' });
    if (res.queued === 0) {
      toast('Все треки плейлиста уже скачаны', 'ok');
      return;
    }
    toast(`Запущено скачивание треков: ${res.queued}`, 'ok');
    pollBatchJob(res.job_id);
  } catch (err) {
    toast(err.message, 'err');
  }
}

function pollBatchJob(jobId) {
  if (state.batchPollTimer) clearInterval(state.batchPollTimer);
  const tick = async () => {
    try {
      const job = await api(`/api/jobs/${jobId}`);
      state.batchJob = job;
      renderGlobalJobDock();
      if (state.activeView === 'playlist') {
        const banner = document.querySelector('.batch-progress-banner');
        if (banner) {
          banner.outerHTML = renderBatchBannerHtml();
        } else {
          await renderPlaylistView();
        }
        const dismiss = $('dismissBatchBtn');
        if (dismiss) dismiss.onclick = () => { state.batchJob = null; renderPlaylistView(); };
      }
      if (job.done) {
        clearInterval(state.batchPollTimer);
        state.batchPollTimer = null;
        await loadPlaylists();
        await reloadCurrentView();
        toast(`Готово: скачано ${job.completed} из ${job.total}`, 'ok');
      }
    } catch {
      clearInterval(state.batchPollTimer);
      state.batchPollTimer = null;
    }
  };
  tick();
  state.batchPollTimer = setInterval(tick, 1400);
}

const TRACK_TABLE_PAGE_SIZE = 200;

function renderTrackRowsSliceHtml(tracks, startIdx, endIdx, draggable) {
  const curId = state.player.currentTrack && !state.player.currentTrack.isExternal ? state.player.currentTrack.id : null;
  const eqPaused = !state.player.playing;
  const allowDrag = Boolean(draggable) && !isTouchPrimaryDevice();
  return tracks
    .slice(startIdx, endIdx)
    .map((t, offset) => {
      const idx = startIdx + offset;
      const cov = coverSrc(t);
      const isPlaying = Boolean(curId && curId === t.id);
      const isDl = state.downloadingIds.has(t.id);
      const dlClass = t.is_cached ? 'cached' : '';
      const dlTitle = t.is_cached ? 'Трек скачан офлайн' : 'Скачать трек офлайн';
      const dlSvg = isDl
        ? '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2"><path d="M21 12a9 9 0 1 1-6.22-8.56"/></svg>'
        : (t.is_cached
            ? '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4"><polyline points="20 6 9 17 4 12"/></svg>'
            : '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/></svg>');

      return `
        <div class="track-row ${isPlaying ? 'playing' : ''}" data-track-id="${t.id}" ${allowDrag ? 'draggable="true"' : ''}>
          <div class="track-num-col">
            <div class="eq-bars ${eqPaused ? 'paused' : ''}"><span></span><span></span><span></span><span></span></div>
            <span class="track-num-text">${idx + 1}</span>
            <button class="track-row-play-btn" title="Воспроизвести">
              <svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor"><polygon points="6,4 20,12 6,20"/></svg>
            </button>
          </div>
          <div class="track-main-col">
            ${cov ? `<img class="track-thumb" src="${esc(cov)}" loading="lazy" alt="" />` : '<div class="track-thumb"></div>'}
            <div class="track-text">
              <div class="track-title">${esc(t.title)}</div>
              <div class="track-sub">
                ${t.is_cached ? '<span class="track-cached-dot" title="Скачано офлайн">✓</span>' : ''}
                ${t.is_explicit ? '<span class="explicit-badge">E</span>' : ''}
                <span>${esc(t.artist)}</span>
              </div>
            </div>
          </div>
          <div class="track-source-col">${sourceBadge(t.source_type)}</div>
          <div class="track-actions-col">
            <button class="icon-btn dl-btn ${dlClass}" data-dl-id="${t.id}" title="${dlTitle}">${dlSvg}</button>
            <button class="icon-btn" data-addpl-id="${t.id}" title="Добавить в плейлист">
              <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2"><line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/></svg>
            </button>
            <button class="icon-btn like-btn ${t.is_liked ? 'liked' : ''}" data-like-id="${t.id}" title="Любимое">
              <svg width="16" height="16" viewBox="0 0 24 24" fill="${t.is_liked ? 'currentColor' : 'none'}" stroke="currentColor" stroke-width="2"><path d="M12 21.35l-1.45-1.32C5.4 15.36 2 12.28 2 8.5 2 5.42 4.42 3 7.5 3c1.74 0 3.41.81 4.5 2.09C13.09 3.81 14.76 3 16.5 3 19.58 3 22 5.42 22 8.5c0 3.78-3.4 6.86-8.55 11.54L12 21.35z"/></svg>
            </button>
            <button class="icon-btn row-hover-only" data-ctx-id="${t.id}" title="Действия">
              <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor"><circle cx="12" cy="5" r="1.8"/><circle cx="12" cy="12" r="1.8"/><circle cx="12" cy="19" r="1.8"/></svg>
            </button>
          </div>
          <div class="track-dur-col">${fmtMs(t.duration_ms)}</div>
        </div>
      `;
    })
    .join('');
}

function renderTrackTableHtml(tracks, draggable, sortKey = 'custom') {
  const initialCount = Math.min(tracks.length, TRACK_TABLE_PAGE_SIZE);
  const rows = renderTrackRowsSliceHtml(tracks, 0, initialCount, draggable);
  const rem = tracks.length - initialCount;
  const moreHtml = rem > 0
    ? `
      <div class="track-table-more" id="trackTableMoreWrap">
        <button class="pill-secondary" id="loadMoreRowsBtn">Показать ещё (+${Math.min(TRACK_TABLE_PAGE_SIZE, rem)}, показано ${initialCount} из ${tracks.length})</button>
        <button class="pill-secondary" id="loadAllRowsBtn">Показать все (${tracks.length})</button>
      </div>
    `
    : '';

  const isAdded = sortKey === 'added_desc' || sortKey === 'added_asc';
  const addedLabel = sortKey === 'added_desc' ? '# ▼' : (sortKey === 'added_asc' ? '# ▲' : '#');

  const isTitle = ['title_asc', 'title_desc', 'artist_asc', 'artist_desc'].includes(sortKey);
  const titleLabel = sortKey === 'title_asc'
    ? 'Название ▲'
    : (sortKey === 'title_desc'
      ? 'Название ▼'
      : (sortKey === 'artist_asc'
        ? 'Исполн. ▲'
        : (sortKey === 'artist_desc' ? 'Исполн. ▼' : 'Название')));

  const isSource = sortKey === 'source' || sortKey === 'source_desc';
  const sourceLbl = sortKey === 'source' ? 'Источник ▲' : (sortKey === 'source_desc' ? 'Источник ▼' : 'Источник');

  const isDur = sortKey === 'duration_desc' || sortKey === 'duration_asc';
  const durLabel = sortKey === 'duration_desc' ? 'Время ▼' : (sortKey === 'duration_asc' ? 'Время ▲' : 'Время');

  return `
    <div class="track-table-head">
      <button type="button" class="sort-col-btn sort-col-center ${isAdded ? 'is-sorted' : ''}" data-sort-col="added" title="Сортировать по дате добавления">${addedLabel}</button>
      <button type="button" class="sort-col-btn ${isTitle ? 'is-sorted' : ''}" data-sort-col="title" title="Сортировать: Название А–Я / Я–А / Исполнитель">${titleLabel}</button>
      <button type="button" class="col-source sort-col-btn ${isSource ? 'is-sorted' : ''}" data-sort-col="source" title="Сортировать по источнику">${sourceLbl}</button>
      <div style="text-align:right"><span class="actions-head-full">Действия</span><span class="actions-head-short">···</span></div>
      <button type="button" class="sort-col-btn sort-col-right ${isDur ? 'is-sorted' : ''}" data-sort-col="duration" title="Сортировать по длительности">${durLabel}</button>
    </div>
    <div id="trackTableRows">${rows}</div>
    ${moreHtml}
  `;
}

function bindTrackRowElement(row, tracks, trackMap, draggable, playlistId, playCtx) {
  const id = Number(row.dataset.trackId);
  let lastPointerType = '';
  let touchActivatedAt = 0;

  row.onpointerdown = (e) => {
    lastPointerType = e.pointerType || '';
  };

  row.onclick = (e) => {
    if (e.target && e.target.closest('button, a, input, select, textarea')) return;
    const pType = e.pointerType || lastPointerType;
    if (!isSingleTapTrackEvent(pType)) return;
    touchActivatedAt = Date.now();
    playTrackFromList(id, tracks, playCtx);
  };

  row.ondblclick = (e) => {
    if (e.target && e.target.closest('button, a, input, select, textarea')) return;
    const pType = e.pointerType || lastPointerType;
    if (isSingleTapTrackEvent(pType) || (Date.now() - touchActivatedAt) < 600) return;
    playTrackFromList(id, tracks, playCtx);
  };
  const playBtn = row.querySelector('.track-row-play-btn');
  if (playBtn) playBtn.onclick = (e) => { e.stopPropagation(); playTrackFromList(id, tracks, playCtx); };

  const dlBtn = row.querySelector('[data-dl-id]');
  if (dlBtn) dlBtn.onclick = (e) => { e.stopPropagation(); downloadSingleTrack(id, dlBtn); };

  const addPlBtn = row.querySelector('[data-addpl-id]');
  if (addPlBtn) {
    addPlBtn.onclick = (e) => {
      e.stopPropagation();
      const tr = trackMap.get(id);
      if (tr) openAddToPlaylistModal(tr);
    };
  }

  const likeBtn = row.querySelector('[data-like-id]');
  if (likeBtn) likeBtn.onclick = (e) => { e.stopPropagation(); toggleTrackLike(id); };

  const ctxBtn = row.querySelector('[data-ctx-id]');
  if (ctxBtn) {
    ctxBtn.onclick = (e) => {
      e.stopPropagation();
      const tr = trackMap.get(id);
      if (tr) openTrackContextMenu(tr, e.clientX, e.clientY, playlistId);
    };
  }

  row.oncontextmenu = (e) => {
    e.preventDefault();
    const tr = trackMap.get(id);
    if (tr) openTrackContextMenu(tr, e.clientX, e.clientY, playlistId);
  };

  if (draggable && playlistId && !isTouchPrimaryDevice()) {
    row.ondragstart = () => { state.dragTrackId = id; };
    row.ondragover = (e) => { e.preventDefault(); row.classList.add('drag-over'); };
    row.ondragleave = () => row.classList.remove('drag-over');
    row.ondrop = async (e) => {
      e.preventDefault();
      row.classList.remove('drag-over');
      if (!state.dragTrackId || state.dragTrackId === id) return;
      const order = tracks.map((t) => t.id);
      const fromIdx = order.indexOf(state.dragTrackId);
      const toIdx = order.indexOf(id);
      if (fromIdx < 0 || toIdx < 0) return;
      const [moved] = order.splice(fromIdx, 1);
      order.splice(toIdx, 0, moved);
      await api(`/api/playlists/${playlistId}/reorder`, { method: 'PUT', body: { track_ids: order } });
      await renderPlaylistView();
    };
  }
}

function bindTrackTableEvents(tracks, draggable, playlistId, sortCtx = null) {
  if (state.trackTableObserver) {
    state.trackTableObserver.disconnect();
    state.trackTableObserver = null;
  }
  if (sortCtx && sortCtx.viewKey && typeof sortCtx.onSort === 'function') {
    document.querySelectorAll('.track-table-head [data-sort-col]').forEach((btn) => {
      btn.onclick = () => {
        const col = btn.dataset.sortCol;
        const nextMode = nextSortModeForColumn(getViewSortMode(sortCtx.viewKey), col);
        setViewSortMode(sortCtx.viewKey, nextMode);
        sortCtx.onSort();
      };
    });
  }
  const playCtx = {
    view: playlistId ? 'playlist' : state.activeView,
    playlistId: playlistId || null,
  };
  const trackMap = new Map(tracks.map((t) => [t.id, t]));
  const rowsHost = $('trackTableRows');
  const rootEl = rowsHost || document;
  rootEl.querySelectorAll('.track-row').forEach((row) => {
    bindTrackRowElement(row, tracks, trackMap, draggable, playlistId, playCtx);
  });

  let renderedCount = Math.min(tracks.length, TRACK_TABLE_PAGE_SIZE);
  const appendMoreRows = (batchSize) => {
    if (!rowsHost || renderedCount >= tracks.length) return;
    const nextEnd = Math.min(tracks.length, renderedCount + batchSize);
    const html = renderTrackRowsSliceHtml(tracks, renderedCount, nextEnd, draggable);
    const tpl = document.createElement('template');
    tpl.innerHTML = html;
    const newRows = Array.from(tpl.content.querySelectorAll('.track-row'));
    newRows.forEach((row) => bindTrackRowElement(row, tracks, trackMap, draggable, playlistId, playCtx));
    rowsHost.appendChild(tpl.content);
    renderedCount = nextEnd;
    updatePlayButtons();

    const moreWrap = $('trackTableMoreWrap');
    if (moreWrap) {
      const rem = tracks.length - renderedCount;
      if (rem <= 0) {
        moreWrap.remove();
        if (state.trackTableObserver) {
          state.trackTableObserver.disconnect();
          state.trackTableObserver = null;
        }
      } else {
        const moreBtn = $('loadMoreRowsBtn');
        if (moreBtn) {
          moreBtn.textContent = `Показать ещё (+${Math.min(TRACK_TABLE_PAGE_SIZE, rem)}, показано ${renderedCount} из ${tracks.length})`;
        }
      }
    }
  };

  const moreWrap = $('trackTableMoreWrap');
  const moreBtn = $('loadMoreRowsBtn');
  const allBtn = $('loadAllRowsBtn');
  if (moreBtn) moreBtn.onclick = () => appendMoreRows(TRACK_TABLE_PAGE_SIZE);
  if (allBtn) {
    allBtn.onclick = () => {
      if (tracks.length - renderedCount > 2000) {
        appendMoreRows(1000);
        return;
      }
      appendMoreRows(tracks.length - renderedCount);
    };
  }
  if (moreWrap && 'IntersectionObserver' in window) {
    const obs = new IntersectionObserver(
      (entries) => {
        if (!document.body.contains(moreWrap)) {
          obs.disconnect();
          return;
        }
        if (entries.some((e) => e.isIntersecting)) {
          appendMoreRows(TRACK_TABLE_PAGE_SIZE);
        }
      },
      { root: null, rootMargin: '320px' },
    );
    obs.observe(moreWrap);
    state.trackTableObserver = obs;
  }
}

async function downloadSingleTrack(trackId, btn) {
  if (state.downloadingIds.has(trackId)) return;
  state.downloadingIds.add(trackId);
  if (btn) btn.disabled = true;
  toast('Скачивание трека в офлайн-кэш...', 'ok');
  try {
    const updated = await api(`/api/tracks/${trackId}/cache`, { method: 'POST' });
    state.downloadingIds.delete(trackId);
    if (state.player.currentTrack && state.player.currentTrack.id === trackId) {
      state.player.currentTrack = updated;
    }
    await loadPlaylists();
    await reloadCurrentView();
    toast(`Скачано: ${updated.title}`, 'ok');
  } catch (err) {
    state.downloadingIds.delete(trackId);
    if (btn) btn.disabled = false;
    toast(err.message || 'Не удалось скачать трек', 'err');
  }
}

async function toggleTrackLike(trackId) {
  try {
    const updated = await api(`/api/tracks/${trackId}/like`, { method: 'POST', body: {} });
    applyRefreshedTrackMeta(updated);
    await reloadCurrentView();
  } catch (err) {
    toast(err.message, 'err');
  }
}

// =========================================================================
// Infinite Discovery Feed & Search / Import
// =========================================================================

async function renderFeedView() {
  els.viewContent.innerHTML = `
    <div class="discover-page">
      <div class="discover-hero">
        <h1>Лента открытий</h1>
        <p>Бесконечная подборка треков и видео из YouTube и SoundCloud по вашим интересам.</p>
      </div>
      <div class="card-title-row" style="margin-bottom:0">
        <div class="chip-row" id="feedCategoryChips">
          ${FEED_CATEGORIES.map((c) => `<button class="chip-btn ${state.feed.category === c.id ? 'active' : ''}" data-fcat="${c.id}">${esc(c.label)}</button>`).join('')}
        </div>
        <div class="platform-pills" id="feedPlatformPills">
          ${['all', 'youtube', 'soundcloud'].map((p) => `<button class="platform-pill ${state.feed.platform === p ? 'active' : ''}" data-fplat="${p}">${p === 'all' ? 'Все' : (p === 'youtube' ? 'YouTube' : 'SoundCloud')}</button>`).join('')}
        </div>
      </div>
      <div class="feed-grid" id="feedGrid"></div>
      <div class="scroll-sentinel" id="feedSentinel">Загрузка подборки...</div>
    </div>
  `;

  document.querySelectorAll('[data-fcat]').forEach((btn) => {
    btn.onclick = () => {
      state.feed.category = btn.dataset.fcat;
      resetAndLoadFeed();
      renderFeedView();
    };
  });
  document.querySelectorAll('[data-fplat]').forEach((btn) => {
    btn.onclick = () => {
      state.feed.platform = btn.dataset.fplat;
      resetAndLoadFeed();
      renderFeedView();
    };
  });

  if (!state.feed.items.length && !state.feed.loading) {
    await loadMoreFeed();
  } else {
    renderFeedGrid();
  }
  setupFeedObserver();
}

function resetAndLoadFeed() {
  state.feed.items = [];
  state.feed.page = 0;
  state.feed.hasMore = true;
  state.feed.loading = false;
}

function setupFeedObserver() {
  if (state.feedObserver) state.feedObserver.disconnect();
  const sentinel = $('feedSentinel');
  if (!sentinel) return;
  state.feedObserver = new IntersectionObserver(
    (entries) => {
      if (entries.some((e) => e.isIntersecting)) {
        loadMoreFeed();
      }
    },
    { root: els.viewContent, rootMargin: '260px' }
  );
  state.feedObserver.observe(sentinel);
}

async function loadMoreFeed() {
  if (state.feed.loading || !state.feed.hasMore) return;
  state.feed.loading = true;
  const nextPage = state.feed.page + 1;
  const sentinel = $('feedSentinel');
  if (sentinel) sentinel.textContent = 'Загрузка треков...';

  try {
    const res = await api(`/api/media/feed?category=${encodeURIComponent(state.feed.category)}&platform=${encodeURIComponent(state.feed.platform)}&page=${nextPage}`);
    state.feed.page = nextPage;
    state.feed.hasMore = !!res.has_more;
    const seen = new Set(state.feed.items.map(entryKey));
    for (const item of res.items || []) {
      const k = entryKey(item);
      if (!seen.has(k)) {
        seen.add(k);
        state.feed.items.push(item);
      }
    }
    renderFeedGrid();
  } catch (err) {
    if (sentinel) sentinel.textContent = err.message || 'Ошибка загрузки ленты';
  } finally {
    state.feed.loading = false;
    const s = $('feedSentinel');
    if (s) s.textContent = state.feed.hasMore ? 'Листайте вниз для продолжения' : 'Подборка просмотрена';
  }
}

function renderFeedGrid() {
  const grid = $('feedGrid');
  if (!grid) return;
  grid.innerHTML = state.feed.items
    .map((item, idx) => {
      const k = entryKey(item);
      const added = state.feed.addedKeys.has(k);
      const thumb = extThumbSrc(item.thumbnail);
      return `
        <div class="feed-card" data-fkey="${esc(k)}" data-fidx="${idx}">
          <div class="feed-thumb-wrap">
            ${thumb ? `<img src="${esc(thumb)}" loading="lazy" alt="" />` : ''}
            <div class="feed-thumb-badge">${sourceBadge(item.platform)}</div>
            <button class="feed-play-overlay" data-ext-play="${esc(item.source_url || '')}" data-fidx="${idx}" title="Воспроизвести">
              <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor"><polygon points="6,4 20,12 6,20"/></svg>
            </button>
          </div>
          <div class="feed-card-title" title="${esc(item.title)}">${esc(item.title)}</div>
          <div class="feed-card-sub">${esc(item.artist)} · ${fmtMs(item.duration_ms)}</div>
          <div class="feed-card-footer">
            <button class="${added ? 'pill-secondary active-accent' : 'pill-cta'}" style="width:100%;justify-content:center" data-fadd="${esc(k)}" title="Выбрать плейлист">
              ${added ? '✓ В плейлист ещё' : 'В плейлист'}
            </button>
          </div>
        </div>
      `;
    })
    .join('');

  grid.querySelectorAll('.feed-card[data-fidx]').forEach((card) => {
    card.onclick = (e) => {
      if (e.target && e.target.closest('[data-fadd], a, input, select, textarea')) return;
      playExternalItem(state.feed.items, Number(card.dataset.fidx));
    };
  });
  grid.querySelectorAll('[data-fadd]').forEach((btn) => {
    btn.onclick = (e) => {
      e.stopPropagation();
      const item = state.feed.items.find((x) => entryKey(x) === btn.dataset.fadd);
      if (item) {
        openAddToPlaylistModal(item, {
          onAdded: () => {
            state.feed.addedKeys.add(entryKey(item));
            renderFeedGrid();
          },
        });
      }
    };
  });
  updatePlayButtons();
}

async function addTrackPayloadToPlaylist(plId, plName, itemOrTrack) {
  const isLibTrack = Boolean(itemOrTrack && itemOrTrack.id && !itemOrTrack.isExternal);
  const body = isLibTrack
    ? { track_id: itemOrTrack.id }
    : {
        platform: itemOrTrack.platform || itemOrTrack.source_type || 'youtube',
        source_url: itemOrTrack.source_url,
        source_id: itemOrTrack.source_id,
        source_title: itemOrTrack.source_title,
        title: itemOrTrack.title,
        artist: itemOrTrack.artist,
        duration_ms: itemOrTrack.duration_ms || 0,
        thumbnail: itemOrTrack.thumbnail || itemOrTrack.cover_remote_url || null,
        spotify_id: itemOrTrack.spotify_id || null,
        auto_cache: state.prefs.autoDownload,
      };
  await api(`/api/playlists/${plId}/tracks`, { method: 'POST', body });
  await loadPlaylists();
  if (state.activeView === 'playlist' && state.activePlaylistId === plId) {
    await renderPlaylistView();
  } else if (state.activeView === 'playlists') {
    await renderPlaylistsCatalogView();
  }
  toast(`Добавлено в «${plName}»`, 'ok');
}

async function openAddToPlaylistModal(itemOrTrack, opts = {}) {
  if (!itemOrTrack) return;
  if (!state.playlists.length) {
    await loadPlaylists().catch(() => {});
  }
  let filterText = '';
  const drawPicker = () => {
    const q = filterText.trim().toLowerCase();
    const list = q
      ? state.playlists.filter((p) => `${p.name} ${p.author || ''}`.toLowerCase().includes(q))
      : state.playlists;

    const listHtml = list.length
      ? list
          .map((p) => `
            <button class="picker-pl-row" data-pick-pl="${p.id}">
              ${p.cover_url ? `<img class="picker-pl-thumb" src="${esc(p.cover_url)}" alt="" />` : '<div class="picker-pl-thumb"><svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/></svg></div>'}
              <div class="picker-pl-meta">
                <div class="picker-pl-name">${esc(p.name)}</div>
                <div class="picker-pl-count">${pluralTracks(p.track_count || 0)}</div>
              </div>
              <span style="font-size:13px;font-weight:600;color:var(--accent)">+ Добавить</span>
            </button>
          `)
          .join('')
      : '<div style="padding:14px;text-align:center;color:var(--text-secondary);font-size:13px">Нет подходящих плейлистов</div>';

    showModal(`
      <div class="modal-title">Добавить в плейлист</div>
      <div class="modal-sub" style="margin-bottom:10px">${esc(itemOrTrack.artist || 'Исполнитель')} — ${esc(itemOrTrack.title || 'Трек')}</div>
      <div class="input-row" style="margin-bottom:8px">
        <input class="text-input grow" id="pickerNewPlName" placeholder="Создать новый плейлист и добавить..." />
        <button class="pill-cta" id="pickerCreateAndAddBtn" style="white-space:nowrap">+ Создать</button>
      </div>
      ${state.playlists.length > 4 ? `<input class="text-input" id="pickerFilterInput" value="${esc(filterText)}" placeholder="Поиск плейлиста..." style="width:100%" />` : ''}
      <div class="picker-pl-list" id="pickerPlList">${listHtml}</div>
      <div class="modal-actions" style="margin-top:12px">
        <button class="pill-secondary" id="pickerCloseBtn">Закрыть</button>
      </div>
    `);

    const fInp = $('pickerFilterInput');
    if (fInp) {
      fInp.oninput = () => {
        filterText = fInp.value;
        drawPicker();
        const nextInp = $('pickerFilterInput');
        if (nextInp) {
          nextInp.focus();
          nextInp.setSelectionRange(filterText.length, filterText.length);
        }
      };
    }

    $('pickerCloseBtn').onclick = closeModal;

    $('pickerCreateAndAddBtn').onclick = async () => {
      const name = ($('pickerNewPlName') && $('pickerNewPlName').value.trim()) || '';
      if (!name) return toast('Введите название нового плейлиста', 'err');
      const btn = $('pickerCreateAndAddBtn');
      btn.disabled = true;
      try {
        const created = await api('/api/playlists', {
          method: 'POST',
          body: { name, description: '', author: 'Вы' },
        });
        await addTrackPayloadToPlaylist(created.id, created.name, itemOrTrack);
        closeModal();
        if (typeof opts.onAdded === 'function') opts.onAdded(created.id);
      } catch (err) {
        btn.disabled = false;
        toast(err.message || 'Ошибка создания плейлиста', 'err');
      }
    };

    els.modalDialog.querySelectorAll('[data-pick-pl]').forEach((btn) => {
      btn.onclick = async () => {
        const plId = Number(btn.dataset.pickPl);
        const pl = state.playlists.find((x) => x.id === plId);
        if (!pl) return;
        btn.disabled = true;
        try {
          await addTrackPayloadToPlaylist(plId, pl.name, itemOrTrack);
          closeModal();
          if (typeof opts.onAdded === 'function') opts.onAdded(plId);
        } catch (err) {
          btn.disabled = false;
          toast(err.message || 'Не удалось добавить трек', 'err');
        }
      };
    });
  };
  drawPicker();
}

function renderDiscoverView() {
  const isAlbums = state.search.mode === 'albums';
  els.viewContent.innerHTML = `
    <div class="discover-page">
      <div class="discover-hero" style="display:flex;align-items:flex-start;justify-content:space-between;gap:12px;flex-wrap:wrap">
        <div>
          <h1>Поиск музыки</h1>
          <p>Ищите треки, альбомы и клипы на YouTube, SoundCloud, Apple Music и Яндекс Музыке.</p>
        </div>
        <button class="pill-secondary" id="discGoImportBtn">Импорт по ссылке →</button>
      </div>

      <div class="glass-card">
        <div class="card-title-row">
          <div style="display:flex;align-items:center;gap:10px;flex-wrap:wrap">
            <h2>${isAlbums ? 'Поиск альбомов' : 'Поиск треков и видео'}</h2>
            <div class="platform-pills" id="discModePills">
              <button class="platform-pill ${!isAlbums ? 'active' : ''}" data-smode="tracks">Треки</button>
              <button class="platform-pill ${isAlbums ? 'active' : ''}" data-smode="albums">Альбомы</button>
            </div>
          </div>
          ${!isAlbums ? `
            <div class="platform-pills" id="discPlatformPills">
              ${['all', 'youtube', 'soundcloud'].map((p) => `<button class="platform-pill ${state.search.platform === p ? 'active' : ''}" data-splat="${p}">${p === 'all' ? 'Везде' : (p === 'youtube' ? 'YouTube' : 'SoundCloud')}</button>`).join('')}
            </div>
          ` : ''}
        </div>
        <div class="input-row">
          <input class="text-input grow" id="discSearchInput" value="${esc(state.search.query)}" placeholder="${isAlbums ? 'Введите название альбома или исполнителя' : 'Введите название трека или исполнителя'}" />
          <button class="pill-cta" id="discSearchBtn">Найти</button>
        </div>
        <div class="${isAlbums ? 'album-grid' : 'search-results-list'}" id="discSearchResults"></div>
        <div id="discLoadMoreWrap" style="text-align:center;margin-top:12px"></div>
      </div>
    </div>
  `;

  if ($('discGoImportBtn')) {
    $('discGoImportBtn').onclick = () => switchView('import');
  }
  document.querySelectorAll('[data-smode]').forEach((b) => {
    b.onclick = () => {
      state.search.mode = b.dataset.smode;
      renderDiscoverView();
      if (state.search.query.trim()) {
        const hasRes = state.search.mode === 'albums' ? state.search.albums.length : state.search.items.length;
        if (!hasRes) runMediaSearch(true);
      }
    };
  });
  document.querySelectorAll('[data-splat]').forEach((b) => {
    b.onclick = () => {
      state.search.platform = b.dataset.splat;
      renderDiscoverView();
    };
  });

  $('discSearchInput').oninput = (e) => { state.search.query = e.target.value; };
  $('discSearchBtn').onclick = () => runMediaSearch(true);
  $('discSearchInput').onkeydown = (e) => { if (e.key === 'Enter') runMediaSearch(true); };

  renderSearchResults();
}

function renderImportView() {
  const selectedPl = state.importForm.playlistId !== ''
    ? String(state.importForm.playlistId)
    : '';
  const plOptions = state.playlists
    .map((p) => `<option value="${p.id}" ${String(p.id) === selectedPl ? 'selected' : ''}>${esc(p.name)}</option>`)
    .join('');

  els.viewContent.innerHTML = `
    <div class="discover-page">
      <div class="discover-hero" style="display:flex;align-items:flex-start;justify-content:space-between;gap:12px;flex-wrap:wrap">
        <div>
          <h1>Импорт медиатеки</h1>
          <p>Импортируйте треки и плейлисты любого размера (вплоть до 10 000+ треков) из Яндекс Музыки, Spotify, YouTube, SoundCloud, Bandcamp и CSV.</p>
        </div>
        <div style="display:flex;gap:8px;flex-wrap:wrap">
          <button class="pill-secondary" id="impQrShareBtn">QR / Ссылка</button>
          <button class="pill-secondary" id="impLocalFilesBtn">С устройства</button>
          <button class="pill-secondary" id="impProfileJsonBtn">Профиль JSON</button>
        </div>
      </div>

      <div class="glass-card">
        <div class="card-title-row">
          <h2>Импорт по ссылке с любого сайта</h2>
        </div>
        <div class="input-row" style="margin-bottom:10px">
          <input class="text-input grow" id="importUrlInput" value="${esc(state.importForm.url)}" placeholder="Ссылка из Яндекс Музыки, Spotify, YouTube, SoundCloud, Bandcamp..." />
          <select class="select-input" id="importUrlPlaylistSelect">
            <option value="" ${selectedPl === '' ? 'selected' : ''}>Новый плейлист по ссылке</option>
            ${plOptions}
          </select>
          <button class="pill-cta" id="importUrlBtn">Импортировать</button>
        </div>
        <input class="text-input" id="importNewNameInput" value="${esc(state.importForm.newName)}" placeholder="Название нового плейлиста при импорте (необязательно)" style="width:100%" />
        <div id="importProgressWrap">${renderImportProgressHtml()}</div>
      </div>

      <div class="glass-card">
        <div class="card-title-row">
          <h2>Импорт списка треков или CSV</h2>
        </div>
        <textarea class="textarea-input" id="importTextArea" placeholder="Вставьте строки формата «Исполнитель — Название» или экспорт CSV">${esc(state.importForm.text)}</textarea>
        <div class="input-row" style="margin-top:10px;justify-content:flex-end">
          <input class="text-input" id="importTextPlaylistName" value="${esc(state.importForm.textPlaylistName)}" placeholder="Название нового плейлиста" />
          <button class="pill-cta" id="importTextBtn">Импортировать список</button>
        </div>
      </div>
    </div>
  `;

  if ($('impQrShareBtn')) {
    $('impQrShareBtn').onclick = () => openImportShareModal('');
  }
  if ($('impLocalFilesBtn')) {
    $('impLocalFilesBtn').onclick = () => {
      state.uploadTargetPlaylistId = state.activePlaylistId || null;
      els.localAudioFileInput.click();
    };
  }
  if ($('impProfileJsonBtn')) {
    $('impProfileJsonBtn').onclick = openTransferModal;
  }

  $('importUrlInput').oninput = (e) => { state.importForm.url = e.target.value; };
  $('importUrlPlaylistSelect').onchange = (e) => { state.importForm.playlistId = e.target.value; };
  $('importNewNameInput').oninput = (e) => { state.importForm.newName = e.target.value; };
  $('importTextArea').oninput = (e) => { state.importForm.text = e.target.value; };
  $('importTextPlaylistName').oninput = (e) => { state.importForm.textPlaylistName = e.target.value; };

  bindImportProgressButtons();
  updateDiscoverImportUi();

  $('importUrlBtn').onclick = async () => {
    const url = $('importUrlInput').value.trim();
    if (!url) return toast('Укажите ссылку', 'err');
    const plSel = $('importUrlPlaylistSelect').value;
    const newName = $('importNewNameInput').value.trim();
    try {
      state.importJob = {
        job_id: 'pending',
        job_type: 'import',
        label: 'Импорт по ссылке',
        percent: 4,
        total: 0,
        completed: 0,
        failed: 0,
        status_text: 'Запуск импорта...',
        done: false,
      };
      updateDiscoverImportUi();
      renderGlobalJobDock();
      const res = await api('/api/media/import-url', {
        method: 'POST',
        body: {
          url,
          playlist_id: plSel ? Number(plSel) : null,
          new_playlist_name: newName || null,
          auto_cache: state.prefs.autoDownload,
          async_job: true,
        },
      });
      if (res.job_id) {
        pollImportJob(res.job_id);
      } else {
        await loadPlaylists();
        state.importJob = null;
        updateDiscoverImportUi();
        renderGlobalJobDock();
        toast(`Импортировано треков: ${(res.tracks || []).length}`, 'ok');
        if (res.playlist_id) await switchView('playlist', res.playlist_id);
      }
    } catch (err) {
      state.importJob = {
        job_id: 'err',
        job_type: 'import',
        label: 'Импорт по ссылке',
        percent: 100,
        status_text: err.message || 'Ошибка импорта',
        error: err.message || 'Ошибка импорта',
        done: true,
      };
      updateDiscoverImportUi();
      renderGlobalJobDock();
      toast(err.message, 'err');
    }
  };

  $('importTextBtn').onclick = async () => {
    const text = $('importTextArea').value.trim();
    if (!text) return toast('Вставьте список треков', 'err');
    const newName = $('importTextPlaylistName').value.trim();
    try {
      state.importJob = {
        job_id: 'pending',
        job_type: 'import',
        label: newName || 'Импорт списка',
        percent: 8,
        total: 0,
        completed: 0,
        failed: 0,
        status_text: 'Импорт списка...',
        done: false,
      };
      updateDiscoverImportUi();
      renderGlobalJobDock();
      const res = await api('/api/media/import-text', {
        method: 'POST',
        body: {
          text,
          new_playlist_name: newName || 'Импорт списка',
          async_job: true,
        },
      });
      if (res.job_id) {
        pollImportJob(res.job_id);
      } else {
        await loadPlaylists();
        state.importJob = null;
        updateDiscoverImportUi();
        renderGlobalJobDock();
        toast(`Импортировано треков: ${(res.tracks || []).length}`, 'ok');
        if (res.playlist_id) await switchView('playlist', res.playlist_id);
      }
    } catch (err) {
      state.importJob = {
        job_id: 'err',
        job_type: 'import',
        label: 'Импорт списка',
        percent: 100,
        status_text: err.message || 'Ошибка импорта',
        error: err.message || 'Ошибка импорта',
        done: true,
      };
      updateDiscoverImportUi();
      renderGlobalJobDock();
      toast(err.message, 'err');
    }
  };
}

async function runMediaSearch(reset = true) {
  const input = $('discSearchInput');
  const q = input ? input.value.trim() : state.search.query;
  if (!q) return toast('Введите запрос для поиска', 'err');
  if (state.search.loading) return;

  const isAlbums = state.search.mode === 'albums';
  if (reset) {
    state.search.query = q;
    if (isAlbums) state.search.albums = [];
    else state.search.items = [];
    state.search.page = 0;
  }
  state.search.loading = true;
  const page = state.search.page + 1;
  renderSearchResults();

  try {
    if (isAlbums) {
      const res = await api(`/api/media/albums?q=${encodeURIComponent(q)}&page=${page}&limit=12`);
      state.search.page = page;
      state.search.hasMore = !!res.has_more;
      const seen = new Set(state.search.albums.map((a) => `${a.platform}:${a.id}`));
      for (const alb of res.items || []) {
        const k = `${alb.platform}:${alb.id}`;
        if (!seen.has(k)) {
          seen.add(k);
          state.search.albums.push(alb);
        }
      }
    } else {
      const res = await api(`/api/media/search?q=${encodeURIComponent(q)}&platform=${encodeURIComponent(state.search.platform)}&page=${page}&limit=10`);
      state.search.page = page;
      state.search.hasMore = !!res.has_more;
      const seen = new Set(state.search.items.map(entryKey));
      for (const item of res.items || []) {
        const k = entryKey(item);
        if (!seen.has(k)) {
          seen.add(k);
          state.search.items.push(item);
        }
      }
    }
  } catch (err) {
    toast(err.message, 'err');
  } finally {
    state.search.loading = false;
    renderSearchResults();
  }
}

function renderSearchResults() {
  const box = $('discSearchResults');
  const more = $('discLoadMoreWrap');
  if (!box) return;

  if (state.search.mode === 'albums') {
    const albs = state.search.albums || [];
    if (state.search.loading && !albs.length) {
      box.innerHTML = '<div style="padding:18px;color:var(--text-secondary)">Поиск альбомов...</div>';
      if (more) more.innerHTML = '';
      return;
    }
    if (!albs.length) {
      box.innerHTML = '';
      if (more) more.innerHTML = '';
      return;
    }
    box.innerHTML = albs.map((alb, idx) => {
      const cov = extThumbSrc(alb.cover_url);
      return `
        <div class="album-card" data-search-alb="${idx}">
          <div class="album-card-cover-wrap">
            ${cov
              ? `<img src="${esc(cov)}" loading="lazy" alt="" />`
              : `<svg width="44" height="44" viewBox="0 0 24 24" fill="currentColor"><path d="M12 2a10 10 0 1 0 10 10A10 10 0 0 0 12 2zm0 14.5a4.5 4.5 0 1 1 0-9 4.5 4.5 0 0 1 0 9z"/></svg>`}
          </div>
          <div>
            <div class="album-card-title">${esc(alb.title)}</div>
            <div class="album-card-sub">${esc(alb.artist)}${alb.year ? ` · ${esc(alb.year)}` : ''}${alb.track_count ? ` · ${alb.track_count} тр.` : ''}</div>
          </div>
          <div class="album-card-actions">
            <button class="pill-secondary" data-alb-inspect="${idx}" style="padding:6px 10px;font-size:12px;flex:1;justify-content:center">Открыть</button>
            <button class="pill-cta" data-alb-save="${idx}" style="padding:6px 10px;font-size:12px;flex:1;justify-content:center">+ Сохранить</button>
          </div>
        </div>
      `;
    }).join('');

    box.querySelectorAll('[data-search-alb]').forEach((card) => {
      card.onclick = (e) => {
        if (e.target && e.target.closest('button')) return;
        const alb = albs[Number(card.dataset.searchAlb)];
        if (alb) openAlbumPreviewModal(alb);
      };
    });
    box.querySelectorAll('[data-alb-inspect]').forEach((btn) => {
      btn.onclick = (e) => {
        e.stopPropagation();
        const alb = albs[Number(btn.dataset.albInspect)];
        if (alb) openAlbumPreviewModal(alb);
      };
    });
    box.querySelectorAll('[data-alb-save]').forEach((btn) => {
      btn.onclick = async (e) => {
        e.stopPropagation();
        const alb = albs[Number(btn.dataset.albSave)];
        if (!alb) return;
        btn.disabled = true;
        btn.textContent = 'Импорт...';
        await importAlbumFromUrl(alb);
        btn.textContent = 'Сохранено';
      };
    });

    if (more) {
      more.innerHTML = state.search.hasMore
        ? `<button class="pill-secondary" id="discLoadMoreBtn">${state.search.loading ? 'Загрузка...' : 'Ещё альбомы'}</button>`
        : '';
      const lb = $('discLoadMoreBtn');
      if (lb) lb.onclick = () => runMediaSearch(false);
    }
    return;
  }

  if (state.search.loading && !state.search.items.length) {
    box.innerHTML = '<div style="padding:18px;color:var(--text-secondary)">Поиск...</div>';
    if (more) more.innerHTML = '';
    return;
  }
  if (!state.search.items.length) {
    box.innerHTML = '';
    if (more) more.innerHTML = '';
    return;
  }

  box.innerHTML = state.search.items
    .map((item, idx) => {
      const k = entryKey(item);
      const added = state.search.addedKeys.has(k);
      const thumb = extThumbSrc(item.thumbnail);
      return `
        <div class="search-result-card" data-sidx="${idx}">
          ${thumb ? `<img class="result-thumb" src="${esc(thumb)}" loading="lazy" alt="" />` : '<div class="result-thumb"></div>'}
          <div class="result-meta">
            <div class="result-title">${esc(item.title)}</div>
            <div class="result-sub">
              <span>${esc(item.artist)}</span>
              <span>·</span>
              <span>${fmtMs(item.duration_ms)}</span>
              ${sourceBadge(item.platform)}
            </div>
          </div>
          <div class="result-actions">
            <button class="icon-btn" data-ext-play="${esc(item.source_url || '')}" data-sidx="${idx}" title="Воспроизвести">
              <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor"><polygon points="6,4 20,12 6,20"/></svg>
            </button>
            <button class="${added ? 'pill-secondary active-accent' : 'pill-cta'}" data-sadd="${esc(k)}" title="Выбрать плейлист">
              ${added ? '✓ В плейлист ещё' : 'Добавить'}
            </button>
          </div>
        </div>
      `;
    })
    .join('');

  box.querySelectorAll('.search-result-card[data-sidx]').forEach((card) => {
    card.onclick = (e) => {
      if (e.target && e.target.closest('button, a, input, select, textarea')) return;
      playExternalItem(state.search.items, Number(card.dataset.sidx));
    };
  });
  box.querySelectorAll('[data-ext-play]').forEach((btn) => {
    btn.onclick = (e) => { e.stopPropagation(); playExternalItem(state.search.items, Number(btn.dataset.sidx)); };
  });
  box.querySelectorAll('[data-sadd]').forEach((btn) => {
    btn.onclick = (e) => {
      e.stopPropagation();
      const item = state.search.items.find((x) => entryKey(x) === btn.dataset.sadd);
      if (item) {
        openAddToPlaylistModal(item, {
          onAdded: () => {
            state.search.addedKeys.add(entryKey(item));
            renderSearchResults();
          },
        });
      }
    };
  });
  updatePlayButtons();

  if (more) {
    more.innerHTML = state.search.hasMore
      ? `<button class="pill-secondary" id="discLoadMoreBtn">${state.search.loading ? 'Загрузка...' : 'Загрузить ещё'}</button>`
      : '';
    const lb = $('discLoadMoreBtn');
    if (lb) lb.onclick = () => runMediaSearch(false);
  }
}

// =========================================================================
// Context Menu & Modals (Playlists, Source Switch, Settings)
// =========================================================================

function closeContextMenu() {
  els.contextMenu.classList.add('hidden');
  state.contextTrack = null;
}

function openConfirmModal({ title, message, confirmLabel = 'Подтвердить', danger = false, onConfirm }) {
  showModal(`
    <h2 class="modal-title">${esc(title)}</h2>
    <p class="modal-desc">${esc(message)}</p>
    <div class="modal-actions">
      <button class="pill-secondary" id="cfmCancelBtn">Отмена</button>
      <button class="${danger ? 'pill-secondary pill-danger' : 'pill-cta'}" id="cfmOkBtn">${esc(confirmLabel)}</button>
    </div>
  `);
  $('cfmCancelBtn').onclick = closeModal;
  $('cfmOkBtn').onclick = async () => {
    const btn = $('cfmOkBtn');
    btn.disabled = true;
    try {
      await onConfirm();
      closeModal();
    } catch (err) {
      btn.disabled = false;
      toast(err.message || 'Ошибка', 'err');
    }
  };
}

function openConfirmDeletePlaylistModal(pl) {
  openConfirmModal({
    title: 'Удалить плейлист',
    message: `Удалить плейлист «${pl.name}»? Треки останутся в разделе «Все треки», если они есть в медиатеке.`,
    confirmLabel: 'Удалить',
    danger: true,
    onConfirm: async () => {
      await api(`/api/playlists/${pl.id}`, { method: 'DELETE' });
      if (state.activePlaylistId === pl.id) {
        state.activePlaylistId = null;
      }
      await loadPlaylists();
      await switchView('playlist');
      toast('Плейлист удалён', 'ok');
    },
  });
}

function openPlaylistContextMenu(pl, x, y) {
  const items = [
    { id: 'plOpen', label: 'Открыть плейлист' },
    { id: 'plDownload', label: 'Скачать плейлист офлайн' },
    { id: 'plEdit', label: 'Переименовать' },
    { sep: true },
    { id: 'plDelete', label: 'Удалить плейлист', danger: true },
  ];

  els.contextMenu.innerHTML = items
    .map((it) => it.sep
      ? '<div class="context-sep"></div>'
      : `<button class="context-item ${it.danger ? 'danger' : ''}" data-ctx-pl="${it.id}">${esc(it.label)}</button>`)
    .join('');

  els.contextMenu.classList.remove('hidden');
  const rect = els.contextMenu.getBoundingClientRect();
  const left = Math.min(x, window.innerWidth - rect.width - 10);
  const top = Math.min(y, window.innerHeight - rect.height - 10);
  els.contextMenu.style.left = `${Math.max(8, left)}px`;
  els.contextMenu.style.top = `${Math.max(8, top)}px`;

  els.contextMenu.querySelectorAll('[data-ctx-pl]').forEach((btn) => {
    btn.onclick = async () => {
      const act = btn.dataset.ctxPl;
      closeContextMenu();
      if (act === 'plOpen') await switchView('playlist', pl.id);
      else if (act === 'plDownload') await startPlaylistDownload(pl.id);
      else if (act === 'plEdit') openEditPlaylistModal(pl);
      else if (act === 'plDelete') openConfirmDeletePlaylistModal(pl);
    };
  });
}

function openTrackContextMenu(track, x, y, playlistId) {
  state.contextTrack = { track, playlistId };
  const dlFmtLabel = String((state.serverSettings && state.serverSettings.download_format) || 'mp3').toUpperCase();
  const items = [
    { id: 'lyrics', label: 'Текст песни' },
    { id: 'addToPl', label: 'Добавить в плейлист...' },
    { id: 'shareTrack', label: 'Поделиться (QR / ссылка)' },
    { id: 'playNext', label: 'Воспроизвести следующим' },
    { id: 'addQueue', label: 'Добавить в очередь' },
    { id: 'download', label: track.is_cached ? 'Обновить аудиокэш' : 'Скачать трек офлайн' },
    { id: 'exportMusic', label: `Сохранить в Музыку (${dlFmtLabel})` },
    { id: 'downloadFile', label: 'Скачать файл (MP3 / FLAC)' },
    { id: 'dlVideo', label: track.is_video_cached ? 'Обновить видеофон' : 'Скачать видеофон в офлайн' },
  ];
  if (track.is_video_cached) {
    items.push({ id: 'delVideo', label: 'Удалить офлайн-видеофон' });
  }
  items.push(
    { sep: true },
    { id: 'switchSrc', label: 'Выбрать другой источник' },
    { id: 'editMeta', label: 'Редактировать название' },
  );
  if (playlistId) {
    items.push({ id: 'removePl', label: 'Убрать из плейлиста', danger: true });
  }
  items.push({ id: 'deleteTr', label: 'Удалить из библиотеки', danger: true });

  els.contextMenu.innerHTML = items
    .map((it) => it.sep
      ? '<div class="context-sep"></div>'
      : `<button class="context-item ${it.danger ? 'danger' : ''}" data-ctx-act="${it.id}">${esc(it.label)}</button>`)
    .join('');

  els.contextMenu.classList.remove('hidden');
  const rect = els.contextMenu.getBoundingClientRect();
  const left = Math.min(x, window.innerWidth - rect.width - 10);
  const top = Math.min(y, window.innerHeight - rect.height - 10);
  els.contextMenu.style.left = `${Math.max(8, left)}px`;
  els.contextMenu.style.top = `${Math.max(8, top)}px`;

  els.contextMenu.querySelectorAll('[data-ctx-act]').forEach((btn) => {
    btn.onclick = async () => {
      const act = btn.dataset.ctxAct;
      closeContextMenu();
      if (act === 'lyrics') {
        const cur = state.player.currentTrack;
        const isCurrent = cur && ((track.id && cur.id === track.id) || (track.source_url && cur.source_url === track.source_url));
        if (isCurrent) openLyricsMainView(track);
        else openTrackLyricsModal(track);
      }
      else if (act === 'addToPl') openAddToPlaylistModal(track);
      else if (act === 'shareTrack') openShareModal({ type: 'track', track });
      else if (act === 'playNext') addToQueue(track, true);
      else if (act === 'addQueue') addToQueue(track, false);
      else if (act === 'download') await downloadSingleTrack(track.id, null);
      else if (act === 'exportMusic') {
        try {
          toast('Сохранение трека в папку Музыка...', 'ok');
          const res = await api(`/api/tracks/${track.id}/export-music`, { method: 'POST' });
          toast(`Сохранено в Музыку: ${res.exported_name || res.exported_path || 'готово'}`, 'ok');
          await reloadCurrentView();
        } catch (err) {
          toast(err.message || 'Не удалось сохранить файл', 'err');
        }
      } else if (act === 'downloadFile') {
        toast('Подготовка аудиофайла...', 'ok');
        const link = document.createElement('a');
        link.href = `/api/tracks/${track.id}/download-file`;
        link.download = '';
        document.body.appendChild(link);
        link.click();
        link.remove();
      } else if (act === 'dlVideo') {
        try {
          toast('Загрузка видеофона в офлайн...', 'ok');
          const updated = await api(`/api/tracks/${track.id}/cache-video`, { method: 'POST' });
          applyRefreshedTrackMeta(updated);
          toast('Видеофон сохранён офлайн', 'ok');
          if (state.player.currentTrack && state.player.currentTrack.id === track.id) {
            setupTrackVideoBackground(updated, false);
          }
        } catch (err) {
          toast(err.message, 'err');
        }
      } else if (act === 'delVideo') {
        try {
          const updated = await api(`/api/tracks/${track.id}/cache-video`, { method: 'DELETE' });
          applyRefreshedTrackMeta(updated);
          toast('Видеофон удалён из офлайна', 'ok');
          await reloadCurrentView();
        } catch (err) {
          toast(err.message, 'err');
        }
      } else if (act === 'switchSrc') openSwitchSourceModal(track);
      else if (act === 'editMeta') openEditTrackModal(track);
      else if (act === 'removePl' && playlistId) {
        await api(`/api/playlists/${playlistId}/tracks/${track.id}`, { method: 'DELETE' });
        if (state.activePlaylist && state.activePlaylist.id === playlistId && Array.isArray(state.activePlaylist.tracks)) {
          state.activePlaylist.tracks = state.activePlaylist.tracks.filter((t) => t.id !== track.id);
          state.activePlaylist.track_count = state.activePlaylist.tracks.length;
        }
        await loadPlaylists();
        await reloadCurrentView();
        toast('Трек убран из плейлиста', 'ok');
      } else if (act === 'deleteTr') {
        openConfirmModal({
          title: 'Удалить трек',
          message: `Удалить «${track.title}» из библиотеки?`,
          confirmLabel: 'Удалить',
          danger: true,
          onConfirm: async () => {
            await api(`/api/tracks/${track.id}`, { method: 'DELETE' });
            if (state.activePlaylist && Array.isArray(state.activePlaylist.tracks)) {
              state.activePlaylist.tracks = state.activePlaylist.tracks.filter((t) => t.id !== track.id);
              state.activePlaylist.track_count = state.activePlaylist.tracks.length;
            }
            state.player.queue = state.player.queue.filter((qt) => !qt || qt.id !== track.id);
            await loadPlaylists();
            await reloadCurrentView();
            toast('Трек удалён', 'ok');
          },
        });
      }
    };
  });
}

// =========================================================================
// Synced & Plain Lyrics (Desktop Modal + Mobile Fullscreen Panel)
// =========================================================================

function countWordSyllableWeight(word) {
  const s = String(word || '').toLowerCase();
  const vowelGroups = s.match(/[аеёиоуыэюяaeiouy]+/gi);
  let syl = vowelGroups ? vowelGroups.length : 0;
  if (syl === 0) {
    const alnum = s.replace(/[^0-9a-zа-яё]/gi, '');
    syl = Math.max(1, Math.round(alnum.length / 2.8));
  }
  let weight = Math.max(0.85, syl * 0.92 + Math.min(0.6, s.length * 0.04));
  if (/[,;—:–-]$/.test(s)) weight += 0.85;
  else if (/[.!?…]$/.test(s)) weight += 1.25;
  return weight;
}

function parseLrcLines(syncedText) {
  if (!syncedText) return [];
  const lineTimeRe = /\[(\d{1,3}):(\d{2})(?:\.(\d{1,3}))?\]/g;
  const wordTimeRe = /<(\d{1,3}):(\d{2})(?:\.(\d{1,3}))?>/g;
  const offsetMatch = String(syncedText).match(/\[offset:\s*([+-]?\d+)\s*\]/i);
  const headerOffsetSec = offsetMatch ? (parseInt(offsetMatch[1], 10) || 0) / 1000 : 0;

  const parseTs = (m) => {
    const mins = parseInt(m[1], 10);
    const secs = parseInt(m[2], 10);
    const msRaw = (m[3] || '0').padEnd(3, '0').slice(0, 3);
    return Math.max(0, mins * 60 + secs + parseInt(msRaw, 10) / 1000 - headerOffsetSec);
  };

  const events = [];
  for (const rawLine of String(syncedText).split(/\r?\n/)) {
    const stamps = [];
    let m;
    lineTimeRe.lastIndex = 0;
    while ((m = lineTimeRe.exec(rawLine)) !== null) {
      stamps.push(parseTs(m));
    }
    if (!stamps.length) continue;

    const afterLine = rawLine.replace(/\[\d{1,3}:\d{2}(?:\.\d{1,3})?\]/g, '').trim();
    const plainBody = afterLine.replace(/<\d{1,3}:\d{2}(?:\.\d{1,3})?>/g, '').replace(/\s+/g, ' ').trim();
    const isBreakOnly = !plainBody || /^[♪♫•·.\-—~_\s]+$/.test(plainBody);
    if (isBreakOnly) {
      for (const ts of stamps) {
        events.push({ timeSec: ts, isBreak: true, text: '', words: null, sylWeight: 0 });
      }
      continue;
    }

    // Parse enhanced <mm:ss.xx> word timestamps if present (splitting multi-word chunks evenly by syllable weight)
    const enhancedWords = [];
    if (stamps.length === 1 && wordTimeRe.test(afterLine)) {
      wordTimeRe.lastIndex = 0;
      const parts = afterLine.split(/<(\d{1,3}:\d{2}(?:\.\d{1,3})?)>/g);
      const segments = [];
      let curT = stamps[0];
      for (let i = 0; i < parts.length; i++) {
        if (i % 2 === 1) {
          const tm = /^(\d{1,3}):(\d{2})(?:\.(\d{1,3}))?$/.exec(parts[i]);
          if (tm) curT = parseTs(tm);
        } else if (parts[i].trim()) {
          segments.push({ text: parts[i].trim(), startSec: curT });
        }
      }
      for (let si = 0; si < segments.length; si++) {
        const seg = segments[si];
        const segEnd = si + 1 < segments.length ? Math.max(seg.startSec + 0.12, segments[si + 1].startSec) : null;
        const subTokens = seg.text.split(/\s+/).filter(Boolean);
        if (subTokens.length === 1) {
          enhancedWords.push({
            text: subTokens[0],
            startSec: seg.startSec,
            endSec: segEnd ?? (seg.startSec + Math.max(0.22, countWordSyllableWeight(subTokens[0]) * 0.21)),
          });
        } else if (subTokens.length > 1) {
          const sw = subTokens.map((t) => countWordSyllableWeight(t));
          const sumSw = sw.reduce((a, b) => a + b, 0) || 1;
          const totalSegDur = segEnd != null ? (segEnd - seg.startSec) : Math.max(0.4, sumSw * 0.21);
          let cur = seg.startSec;
          subTokens.forEach((tok, ti) => {
            const wDur = totalSegDur * (sw[ti] / sumSw);
            enhancedWords.push({ text: tok, startSec: cur, endSec: cur + Math.max(0.08, wDur) });
            cur += wDur;
          });
        }
      }
    }

    const tokens = plainBody.split(/\s+/).filter(Boolean);
    const sylWeight = tokens.reduce((acc, tok, idx) => {
      const w = countWordSyllableWeight(tok);
      return acc + (idx === tokens.length - 1 ? w * 1.22 : w);
    }, 0);

    for (const ts of stamps) {
      events.push({
        timeSec: ts,
        isBreak: false,
        text: plainBody,
        tokens,
        sylWeight,
        words: enhancedWords.length ? enhancedWords.map((w) => ({ ...w })) : null,
      });
    }
  }

  events.sort((a, b) => a.timeSec - b.timeSec || (a.isBreak === b.isBreak ? 0 : (a.isBreak ? -1 : 1)));

  // Estimate tight-line vocal paces (sec per syllable weight) to handle tempo changes without stretching pauses
  const rawPaces = new Array(events.length).fill(null);
  for (let i = 0; i < events.length; i++) {
    const item = events[i];
    if (item.isBreak || item.sylWeight < 3.5) continue;
    const nextTs = i + 1 < events.length ? events[i + 1].timeSec : null;
    if (nextTs == null) continue;
    const gap = nextTs - item.timeSec - 0.06;
    if (gap >= 0.65 && gap <= 4.4) {
      rawPaces[i] = Math.max(0.11, Math.min(0.36, gap / item.sylWeight));
    }
  }
  const allPaces = rawPaces.filter((x) => x !== null).sort((a, b) => a - b);
  const globalSecPerSyl = allPaces.length
    ? allPaces[Math.floor(allPaces.length / 2)]
    : 0.21;

  const localSecPerSyl = (idx) => {
    const local = [];
    for (let j = Math.max(0, idx - 6); j <= Math.min(events.length - 1, idx + 6); j++) {
      if (rawPaces[j] !== null) local.push(rawPaces[j]);
    }
    if (local.length >= 2) {
      local.sort((a, b) => a - b);
      return local[Math.floor(local.length / 2)];
    }
    return globalSecPerSyl;
  };

  const outLines = [];
  for (let i = 0; i < events.length; i++) {
    const item = events[i];
    if (item.isBreak) continue;
    const nextTs = i + 1 < events.length ? events[i + 1].timeSec : item.timeSec + 4.5;
    const rawGap = Math.max(0.55, nextTs - item.timeSec - 0.06);
    const pace = localSecPerSyl(i);
    const estVocalDur = Math.max(0.65, item.sylWeight * pace + 0.16);
    // Cap long instrumental gaps to the estimated phrase singing duration so words don't crawl at snail speed
    const dur = rawGap > estVocalDur * 1.25
      ? Math.max(0.65, Math.min(rawGap, estVocalDur * 1.18))
      : rawGap;
    item.endSec = item.timeSec + dur;

    if (!item.words) {
      const weights = item.tokens.map((tok, ti) => {
        const w = countWordSyllableWeight(tok);
        return ti === item.tokens.length - 1 ? w * 1.22 : w;
      });
      const sumW = weights.reduce((a, b) => a + b, 0) || 1;
      let cursor = item.timeSec;
      item.words = item.tokens.map((tok, idx) => {
        const wDur = dur * (weights[idx] / sumW);
        const w = { text: tok, startSec: cursor, endSec: cursor + Math.max(0.08, wDur) };
        cursor += wDur;
        return w;
      });
    } else if (item.words.length) {
      const lastW = item.words[item.words.length - 1];
      const maxLastDur = Math.max(0.32, countWordSyllableWeight(lastW.text) * pace * 1.6);
      lastW.endSec = Math.max(lastW.startSec + 0.18, Math.min(item.endSec, lastW.startSec + maxLastDur, lastW.endSec));
    }
    outLines.push(item);
  }
  return outLines;
}

function getLyricOffsetKey(track) {
  return trackLyricsKey(track);
}

function loadTrackLyricOffset(track) {
  try {
    const raw = JSON.parse(localStorage.getItem('amorik_lyric_offsets') || '{}');
    const val = Number(raw[getLyricOffsetKey(track)] || 0);
    return Number.isFinite(val) ? Math.max(-15, Math.min(15, val)) : 0;
  } catch {
    return 0;
  }
}

function saveTrackLyricOffset(track, sec) {
  const clean = Math.round(Math.max(-15, Math.min(15, Number(sec) || 0)) * 10) / 10;
  state.lyrics.syncOffsetSec = clean;
  try {
    const raw = JSON.parse(localStorage.getItem('amorik_lyric_offsets') || '{}');
    const key = getLyricOffsetKey(track);
    if (key) {
      if (Math.abs(clean) < 0.05) delete raw[key];
      else raw[key] = clean;
      localStorage.setItem('amorik_lyric_offsets', JSON.stringify(raw));
    }
  } catch {}
  return clean;
}

function trackLyricsKey(track) {
  if (!track) return '';
  return track.id && !track.isExternal ? `id:${track.id}` : `ext:${track.artist || ''}:${track.title || ''}:${track.source_url || ''}`;
}

async function loadTrackLyrics(track, forceRefresh = false) {
  if (!track) return null;
  const key = trackLyricsKey(track);
  if (!forceRefresh && state.lyrics.key === key && state.lyrics.data) {
    return state.lyrics.data;
  }
  state.lyrics.key = key;
  state.lyrics.syncOffsetSec = loadTrackLyricOffset(track);
  state.lyrics.loading = true;
  state.lyrics.error = null;
  state.lyrics.parsedLines = [];
  state.lyrics.activeLineIdx = -1;
  try {
    let data;
    if (track.id && !track.isExternal) {
      data = await api(`/api/tracks/${track.id}/lyrics${forceRefresh ? '?refresh=1' : ''}`);
    } else {
      const q = new URLSearchParams({
        artist: track.artist || '',
        title: track.title || '',
        url: track.source_url || '',
        duration_ms: String(track.duration_ms || 0),
      });
      data = await api(`/api/media/lyrics?${q.toString()}`);
    }
    state.lyrics.data = data;
    state.lyrics.parsedLines = parseLrcLines(data && data.synced_lyrics);
    state.lyrics.loading = false;
    return data;
  } catch (err) {
    state.lyrics.loading = false;
    state.lyrics.error = err.message || 'Не удалось загрузить текст';
    return null;
  }
}

function renderLyricsBodyHtml() {
  if (state.lyrics.loading) {
    return '<div style="padding:24px;text-align:center;color:var(--text-secondary)">Поиск текста песни...</div>';
  }
  if (state.lyrics.error) {
    return `<div style="padding:18px;text-align:center;color:var(--text-secondary)">${esc(state.lyrics.error)}</div>`;
  }
  const d = state.lyrics.data;
  const lines = state.lyrics.parsedLines || [];
  if (lines.length) {
    const curSec = getAudioCurrentTime() + (state.lyrics.syncOffsetSec || 0);
    let activeIdx = -1;
    for (let i = 0; i < lines.length; i++) {
      if (lines[i].timeSec <= curSec + 0.06) activeIdx = i;
      else break;
    }
    state.lyrics.activeLineIdx = activeIdx;
    return lines
      .map((l, i) => {
        const cls = i === activeIdx ? 'active' : (activeIdx >= 0 && i < activeIdx ? 'is-past' : '');
        const wordsHtml = (l.words || []).map((w) => {
          const pct = curSec >= w.endSec ? 100 : (curSec <= w.startSec ? 0 : (((curSec - w.startSec) / Math.max(0.08, w.endSec - w.startSec)) * 100));
          const wCls = pct >= 99.5 ? 'lit' : (pct > 0 ? 'filling' : '');
          return `<span class="lyric-word ${wCls}" data-ws="${w.startSec.toFixed(3)}" data-we="${w.endSec.toFixed(3)}" style="--wp:${pct.toFixed(1)}%">${esc(w.text)}</span>`;
        }).join(' ');
        return `<div class="lyrics-line ${cls}" data-lyric-sec="${l.timeSec.toFixed(2)}" data-lyric-idx="${i}">${wordsHtml}</div>`;
      })
      .join('');
  }
  if (d && d.plain_lyrics) {
    return `<div class="lyrics-plain">${esc(d.plain_lyrics)}</div>`;
  }
  return '<div style="padding:18px;text-align:center;color:var(--text-secondary)">Текст не найден автоматически. Вы можете обновить поиск или вставить текст вручную.</div>';
}

function bindLyricsSeekClicks(container) {
  if (!container) return;
  container.querySelectorAll('[data-lyric-sec]').forEach((el) => {
    el.onclick = () => {
      const sec = Number(el.dataset.lyricSec);
      if (Number.isFinite(sec) && state.player.currentTrack) {
        const audioSec = Math.max(0, sec - (state.lyrics.syncOffsetSec || 0));
        setAudioSeekSec(audioSec);
        if (useNativeIosAudio()) {
          if (!state.player.playing && !state.player.wantPlaying) {
            state.player.wantPlaying = true;
            try { window.AmorikNative.nativeCommand('play', 0); } catch {}
          }
        } else if (els.audioPlayer && els.audioPlayer.paused) {
          state.player.wantPlaying = true;
          els.audioPlayer.play().catch(() => {});
        }
        updateSyncedLyricsHighlight(audioSec);
      }
    };
  });
}

let lyricsAnimRaf = 0;

function stopLyricsAnimationLoop() {
  if (lyricsAnimRaf) {
    cancelAnimationFrame(lyricsAnimRaf);
    lyricsAnimRaf = 0;
  }
}

function startLyricsAnimationLoop() {
  stopLyricsAnimationLoop();
  const step = () => {
    const modalOpen = Boolean($('lyricsModalBox') && els.modalBackdrop && !els.modalBackdrop.classList.contains('hidden'));
    const stageOpen = Boolean(state.activeView === 'lyrics' && $('mainLyricsBox'));
    const mobileOpen = Boolean(state.lyrics.mobileOpen && els.mobileLyricsPanel && !els.mobileLyricsPanel.classList.contains('hidden') && els.mobilePlayerSheet && !els.mobilePlayerSheet.classList.contains('hidden'));
    if (!modalOpen && !stageOpen && !mobileOpen) {
      lyricsAnimRaf = 0;
      return;
    }
    if (state.lyrics.parsedLines && state.lyrics.parsedLines.length) {
      updateSyncedLyricsHighlight(getAudioCurrentTime());
    }
    lyricsAnimRaf = requestAnimationFrame(step);
  };
  lyricsAnimRaf = requestAnimationFrame(step);
}

function bindLyricsScrollPause(box) {
  if (!box || box._scrollPauseBound) return;
  box._scrollPauseBound = true;
  const pause = () => { state.lyrics.userScrollUntil = Date.now() + 4500; };
  box.addEventListener('wheel', pause, { passive: true });
  box.addEventListener('touchstart', pause, { passive: true });
}

function scrollLyricsBoxToCurrent(box, smooth = false) {
  if (!box || box.classList.contains('hidden')) return;
  const target = box.querySelector('.lyrics-line.active');
  if (target) {
    const boxRect = box.getBoundingClientRect();
    const targetRect = target.getBoundingClientRect();
    const top = Math.max(0, box.scrollTop + (targetRect.top - boxRect.top) - Math.max(0, (box.clientHeight - targetRect.height) * 0.42));
    if (smooth) {
      box.scrollTo({ top, behavior: 'smooth' });
    } else {
      box.scrollTop = top;
    }
    return;
  }
  const durSec = getAudioDuration();
  const curSec = getAudioCurrentTime();
  if (durSec > 10 && curSec > 2) {
    const maxScroll = Math.max(0, box.scrollHeight - box.clientHeight);
    if (maxScroll > 0) {
      const ratio = Math.max(0, Math.min(1, curSec / durSec));
      const top = maxScroll * ratio;
      if (smooth) box.scrollTo({ top, behavior: 'smooth' });
      else box.scrollTop = top;
    }
  }
}

function updateSyncedLyricsHighlight(rawAudioSec, forceCenter = false) {
  const lines = state.lyrics.parsedLines;
  if (!lines || !lines.length) return;
  const currentSec = rawAudioSec + (state.lyrics.syncOffsetSec || 0);
  let activeIdx = -1;
  for (let i = 0; i < lines.length; i++) {
    if (lines[i].timeSec <= currentSec + 0.06) activeIdx = i;
    else break;
  }
  const lineChanged = activeIdx !== state.lyrics.activeLineIdx;
  state.lyrics.activeLineIdx = activeIdx;
  const canAutoScroll = forceCenter || Date.now() >= (state.lyrics.userScrollUntil || 0);

  [ $('lyricsModalBox'), $('mainLyricsBox'), els.mobileLyricsPanel ].forEach((box) => {
    if (!box || box.classList.contains('hidden')) return;
    if (lineChanged) {
      box.querySelectorAll('.lyrics-line').forEach((el) => {
        const idx = Number(el.dataset.lyricIdx);
        el.classList.toggle('active', idx === activeIdx);
        el.classList.toggle('is-past', activeIdx >= 0 && idx < activeIdx);
        if (idx !== activeIdx) {
          el.querySelectorAll('.lyric-word').forEach((w) => {
            w.classList.remove('filling', 'lit');
            const wp = idx < activeIdx ? '100%' : '0%';
            if (w._lastWp !== wp) {
              w._lastWp = wp;
              w.style.setProperty('--wp', wp);
            }
          });
        }
      });
      if (activeIdx >= 0 && canAutoScroll) {
        scrollLyricsBoxToCurrent(box, !forceCenter);
      }
    } else if (forceCenter && activeIdx >= 0) {
      scrollLyricsBoxToCurrent(box, false);
    }
    if (activeIdx >= 0) {
      const target = box.querySelector(`.lyrics-line[data-lyric-idx="${activeIdx}"]`);
      if (target) {
        target.querySelectorAll('.lyric-word').forEach((w) => {
          const ws = Number(w.dataset.ws);
          const we = Number(w.dataset.we);
          const pct = currentSec >= we ? 100 : (currentSec <= ws ? 0 : (((currentSec - ws) / Math.max(0.08, we - ws)) * 100));
          const nextLit = pct >= 99.5;
          const nextFill = pct > 0 && pct < 99.5;
          const wpStr = nextFill ? `${pct.toFixed(2)}%` : (nextLit ? '100%' : '0%');
          if (w._lastWp !== wpStr) {
            w._lastWp = wpStr;
            w.style.setProperty('--wp', wpStr);
          }
          w.classList.toggle('lit', nextLit);
          w.classList.toggle('filling', nextFill);
        });
      }
    }
  });
}

function openLyricsMainView(track = null) {
  const tr = track || state.player.currentTrack;
  if (!tr) return toast('Сначала выберите или включите трек', 'ok');
  if (state.activeView !== 'lyrics') {
    state.lyricsReturnView = {
      view: state.activeView || 'playlist',
      playlistId: state.activePlaylistId ?? null,
    };
  }
  state.lyrics.editMode = false;
  if (els.mobilePlayerSheet) els.mobilePlayerSheet.classList.add('hidden');
  setMobileLyricsVisible(false);
  switchView('lyrics', null, state.activeView !== 'lyrics');
}

function closeLyricsMainView() {
  if (state.activeView !== 'lyrics') return;
  stopLyricsAnimationLoop();
  state.lyrics.editMode = false;
  const ret = state.lyricsReturnView || { view: 'playlist', playlistId: state.activePlaylistId };
  state.lyricsReturnView = null;
  switchView(ret.view || 'playlist', ret.playlistId ?? null, false);
}

function toggleLyricsMainView() {
  if (state.activeView === 'lyrics') {
    closeLyricsMainView();
  } else {
    openLyricsMainView(state.player.currentTrack);
  }
}

async function renderLyricsMainView(trackOverride = null) {
  const tr = trackOverride || state.player.currentTrack;
  if (!els.viewContent) return;
  els.viewContent.classList.add('is-lyrics-view');
  updateLyricsToggleButtons();

  if (!tr) {
    els.viewContent.innerHTML = `
      <div class="empty-state" style="margin:auto">
        <h3>Нет активного трека</h3>
        <p style="margin-bottom:14px">Включите любой трек, чтобы увидеть текст песни здесь.</p>
        <button class="pill-cta" id="mainLyricsBackBtn">Вернуться</button>
      </div>
    `;
    const bk = $('mainLyricsBackBtn');
    if (bk) bk.onclick = closeLyricsMainView;
    return;
  }

  const key = trackLyricsKey(tr);
  const needsLoad = state.lyrics.key !== key || (!state.lyrics.data && !state.lyrics.error && !state.lyrics.loading);
  const drawStage = () => {
    if (state.activeView !== 'lyrics' || !els.viewContent) return;
    const d = state.lyrics.data || {};
    const curText = d.synced_lyrics || d.plain_lyrics || '';
    const srcText = d.source ? `Источник: ${d.source}` : (d.synced_lyrics ? 'Синхронизированный LRC' : 'Текст');
    const hasSynced = !state.lyrics.editMode && !!(state.lyrics.parsedLines && state.lyrics.parsedLines.length);
    const cov = coverSrc(tr);
    const offLbl = formatSyncOffsetLabel(state.lyrics.syncOffsetSec);

    els.viewContent.innerHTML = `
      <div class="lyrics-stage">
        <div class="lyrics-stage-header">
          <div class="lyrics-stage-top">
            <div class="lyrics-stage-track">
              ${cov
                ? `<img class="lyrics-stage-cover" src="${esc(cov)}" alt="" />`
                : `<div class="lyrics-stage-cover" style="display:flex;align-items:center;justify-content:center;color:var(--text-secondary)"><svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/></svg></div>`
              }
              <div class="lyrics-stage-meta">
                <div class="lyrics-stage-title">${esc(tr.title)}</div>
                <div class="lyrics-stage-sub">${esc(tr.artist)}${d.source || state.lyrics.parsedLines.length ? ` · ${esc(srcText)}` : ''}</div>
              </div>
            </div>
            <div class="lyrics-stage-actions">
              ${!state.lyrics.editMode ? '<button class="pill-secondary" id="mainLyricsRefreshBtn" style="padding:6px 11px;font-size:12px">Обновить</button>' : ''}
              ${tr.id && !tr.isExternal ? `<button class="pill-secondary" id="mainLyricsToggleEditBtn" style="padding:6px 11px;font-size:12px">${state.lyrics.editMode ? 'Просмотр' : 'Редакт.'}</button>` : ''}
              ${state.lyrics.editMode ? '<button class="pill-cta" id="mainLyricsSaveBtn" style="padding:6px 12px;font-size:12px">Сохранить</button>' : ''}
              <button class="pill-secondary" id="mainLyricsCloseBtn" title="Закрыть текст" style="padding:6px 11px;font-size:12px">Закрыть</button>
            </div>
          </div>
          ${hasSynced ? `
            <div class="lyrics-stage-controls">
              <div class="lyrics-sync-group">
                <button class="lyrics-sync-btn" id="mainLyricsOffMinusBtn" title="Текст позже (-0.5с)">-0.5с</button>
                <button class="lyrics-sync-val" id="mainLyricsOffResetBtn" title="Нажмите для сброса сдвига на 0с">${offLbl}</button>
                <button class="lyrics-sync-btn" id="mainLyricsOffPlusBtn" title="Текст раньше (+0.5с)">+0.5с</button>
              </div>
              <span style="font-size:11.5px;color:var(--text-secondary)">Нажмите на строку для перемотки</span>
            </div>
          ` : ''}
        </div>
        <div class="lyrics-scroll-body" id="mainLyricsBox">
          ${state.lyrics.editMode ? `
            <div class="lyrics-edit-wrap">
              <div class="modal-field" style="margin:0">
                <label>Текст песни (обычный или LRC [мм:сс.xx])</label>
                <textarea class="textarea-input" id="mainLyricsEditArea" style="min-height:320px" placeholder="[00:12.00] Первая строка...">${esc(curText)}</textarea>
              </div>
            </div>
          ` : `
            <div id="mainLyricsLinesWrap">${renderLyricsBodyHtml()}</div>
          `}
        </div>
      </div>
    `;

    const box = $('mainLyricsBox');
    if (!state.lyrics.editMode && box) {
      bindLyricsSeekClicks($('mainLyricsLinesWrap'));
      bindLyricsScrollPause(box);
      state.lyrics.userScrollUntil = 0;
      requestAnimationFrame(() => scrollLyricsBoxToCurrent(box, false));
      startLyricsAnimationLoop();
      const applyOffset = (nextRaw) => {
        const next = saveTrackLyricOffset(tr, nextRaw);
        if ($('mainLyricsOffResetBtn')) $('mainLyricsOffResetBtn').textContent = formatSyncOffsetLabel(next);
        state.lyrics.userScrollUntil = 0;
        updateSyncedLyricsHighlight(getAudioCurrentTime(), true);
      };
      if ($('mainLyricsOffMinusBtn')) $('mainLyricsOffMinusBtn').onclick = () => applyOffset((state.lyrics.syncOffsetSec || 0) - 0.5);
      if ($('mainLyricsOffPlusBtn')) $('mainLyricsOffPlusBtn').onclick = () => applyOffset((state.lyrics.syncOffsetSec || 0) + 0.5);
      if ($('mainLyricsOffResetBtn')) $('mainLyricsOffResetBtn').onclick = () => applyOffset(0);
    } else {
      stopLyricsAnimationLoop();
    }

    if ($('mainLyricsCloseBtn')) $('mainLyricsCloseBtn').onclick = closeLyricsMainView;
    if ($('mainLyricsRefreshBtn')) {
      $('mainLyricsRefreshBtn').onclick = async () => {
        state.lyrics.loading = true;
        drawStage();
        await loadTrackLyrics(tr, true);
        if (state.activeView === 'lyrics') drawStage();
      };
    }
    if ($('mainLyricsToggleEditBtn')) {
      $('mainLyricsToggleEditBtn').onclick = () => {
        state.lyrics.editMode = !state.lyrics.editMode;
        drawStage();
      };
    }
    if ($('mainLyricsSaveBtn')) {
      $('mainLyricsSaveBtn').onclick = async () => {
        const raw = ($('mainLyricsEditArea') && $('mainLyricsEditArea').value) || '';
        const isLrc = /\[\d{1,3}:\d{2}(?:\.\d{1,3})?\]/.test(raw);
        const plain = raw.replace(/\[\d{1,3}:\d{2}(?:\.\d{1,3})?\]/g, '').trim();
        await api(`/api/tracks/${tr.id}/lyrics`, {
          method: 'POST',
          body: {
            plain_lyrics: plain || raw.trim(),
            synced_lyrics: isLrc ? raw.trim() : null,
          },
        });
        state.lyrics.key = null;
        await loadTrackLyrics(tr, false);
        state.lyrics.editMode = false;
        if (state.activeView === 'lyrics') drawStage();
        toast('Текст сохранён', 'ok');
      };
    }
  };

  if (needsLoad && !state.lyrics.editMode) {
    state.lyrics.loading = true;
    drawStage();
    await loadTrackLyrics(tr, false);
    if (state.activeView === 'lyrics') drawStage();
  } else {
    drawStage();
  }
}

function setMobileLyricsVisible(show) {
  state.lyrics.mobileOpen = !!show;
  if (els.mobileSheetCoverWrap) els.mobileSheetCoverWrap.classList.toggle('hidden', !!show);
  if (els.mobileLyricsPanel) els.mobileLyricsPanel.classList.toggle('hidden', !show);
  if (els.mobileSheetLyricsBtn) els.mobileSheetLyricsBtn.classList.toggle('active', !!show);
  if (show && state.player.currentTrack) {
    renderMobileLyricsPanel();
    loadTrackLyrics(state.player.currentTrack).then(() => {
      renderMobileLyricsPanel();
      startLyricsAnimationLoop();
    }).catch(() => {});
  } else {
    stopLyricsAnimationLoop();
  }
}

function formatSyncOffsetLabel(sec) {
  const v = Math.round((Number(sec) || 0) * 10) / 10;
  if (Math.abs(v) < 0.05) return '0с';
  return `${v > 0 ? '+' : ''}${v.toFixed(1)}с`;
}

function renderMobileLyricsPanel() {
  const panel = els.mobileLyricsPanel;
  const tr = state.player.currentTrack;
  if (!panel || !tr) return;
  const srcName = state.lyrics.data && state.lyrics.data.source ? `Источник: ${esc(state.lyrics.data.source)}` : '';
  const hasSynced = !!(state.lyrics.parsedLines && state.lyrics.parsedLines.length);
  const offLbl = formatSyncOffsetLabel(state.lyrics.syncOffsetSec);
  panel.innerHTML = `
    <div style="display:flex;align-items:center;justify-content:space-between;gap:6px;flex-wrap:wrap;margin-bottom:4px">
      <span style="font-size:11.5px;color:var(--text-secondary)">${srcName || 'Текст песни'}</span>
      <div style="display:flex;gap:4px;flex-wrap:wrap;align-items:center">
        ${hasSynced ? `
          <button class="pill-secondary" id="mLyricOffMinusBtn" title="Замедлить текст на 0.5с" style="padding:3px 7px;font-size:11px">-0.5с</button>
          <span id="mLyricOffVal" style="font-size:11px;color:var(--text-secondary);min-width:28px;text-align:center">${offLbl}</span>
          <button class="pill-secondary" id="mLyricOffPlusBtn" title="Ускорить текст на 0.5с" style="padding:3px 7px;font-size:11px">+0.5с</button>
        ` : ''}
        <button class="pill-secondary" id="mLyricRefreshBtn" style="padding:4px 9px;font-size:11.5px">Обновить</button>
        ${tr.id && !tr.isExternal ? '<button class="pill-secondary" id="mLyricEditBtn" style="padding:4px 9px;font-size:11.5px">Редакт.</button>' : ''}
      </div>
    </div>
    <div id="mLyricsLinesWrap">${renderLyricsBodyHtml()}</div>
  `;
  bindLyricsSeekClicks($('mLyricsLinesWrap'));
  bindLyricsScrollPause(panel);
  state.lyrics.userScrollUntil = 0;
  requestAnimationFrame(() => scrollLyricsBoxToCurrent(panel, false));
  const bumpOffset = (delta) => {
    const next = saveTrackLyricOffset(tr, (state.lyrics.syncOffsetSec || 0) + delta);
    if ($('mLyricOffVal')) $('mLyricOffVal').textContent = formatSyncOffsetLabel(next);
    updateSyncedLyricsHighlight(getAudioCurrentTime());
  };
  if ($('mLyricOffMinusBtn')) $('mLyricOffMinusBtn').onclick = () => bumpOffset(-0.5);
  if ($('mLyricOffPlusBtn')) $('mLyricOffPlusBtn').onclick = () => bumpOffset(0.5);
  if ($('mLyricRefreshBtn')) {
    $('mLyricRefreshBtn').onclick = () => {
      state.lyrics.loading = true;
      renderMobileLyricsPanel();
      loadTrackLyrics(tr, true).then(() => renderMobileLyricsPanel());
    };
  }
  if ($('mLyricEditBtn')) {
    $('mLyricEditBtn').onclick = () => openTrackLyricsModal(tr, true);
  }
}

async function openTrackLyricsModal(track, startEditing = false) {
  if (!track) return toast('Сначала выберите или включите трек', 'ok');
  let editMode = !!startEditing;

  const draw = () => {
    const d = state.lyrics.data || {};
    const curText = d.synced_lyrics || d.plain_lyrics || '';
    const srcText = d.source ? `Источник: ${d.source}` : (d.synced_lyrics ? 'Синхронизированный LRC' : 'Текст');

    showModal(`
      <div class="modal-title">${esc(track.title)}</div>
      <div class="modal-sub" style="margin-bottom:10px">${esc(track.artist)}${d.source ? ` · ${esc(srcText)}` : ''}</div>
      ${editMode ? `
        <div class="modal-field">
          <label>Текст песни (обычный или LRC [мм:сс.xx])</label>
          <textarea class="textarea-input" id="mLyricsEditArea" style="min-height:220px" placeholder="[00:12.00] Первая строка...">${esc(curText)}</textarea>
        </div>
      ` : `
        <div class="lyrics-modal-box" id="lyricsModalBox">${renderLyricsBodyHtml()}</div>
      `}
      <div class="modal-actions" style="justify-content:space-between;flex-wrap:wrap;gap:8px;margin-top:12px">
        <div style="display:flex;gap:6px;flex-wrap:wrap;align-items:center">
          ${!editMode && state.lyrics.parsedLines && state.lyrics.parsedLines.length ? `
            <button class="pill-secondary" id="mLyricsOffMinusBtn" title="Текст позже (-0.5с)" style="padding:6px 10px;font-size:12px">-0.5с</button>
            <span id="mLyricsOffVal" style="font-size:12px;color:var(--text-secondary);min-width:30px;text-align:center">${formatSyncOffsetLabel(state.lyrics.syncOffsetSec)}</span>
            <button class="pill-secondary" id="mLyricsOffPlusBtn" title="Текст раньше (+0.5с)" style="padding:6px 10px;font-size:12px">+0.5с</button>
          ` : ''}
          ${!editMode ? '<button class="pill-secondary" id="mLyricsRefreshBtn">Найти снова</button>' : ''}
          ${track.id && !track.isExternal ? `<button class="pill-secondary" id="mLyricsToggleEditBtn">${editMode ? 'Просмотр' : 'Редактировать'}</button>` : ''}
        </div>
        <div style="display:flex;gap:8px">
          ${editMode ? '<button class="pill-cta" id="mLyricsSaveBtn">Сохранить</button>' : ''}
          <button class="pill-cta" id="mLyricsCloseBtn">Закрыть</button>
        </div>
      </div>
    `, 'is-lyrics');

    if (!editMode) {
      const box = $('lyricsModalBox');
      bindLyricsSeekClicks(box);
      bindLyricsScrollPause(box);
      state.lyrics.userScrollUntil = 0;
      requestAnimationFrame(() => scrollLyricsBoxToCurrent(box, false));
      startLyricsAnimationLoop();
      const bumpModalOffset = (delta) => {
        const next = saveTrackLyricOffset(track, (state.lyrics.syncOffsetSec || 0) + delta);
        if ($('mLyricsOffVal')) $('mLyricsOffVal').textContent = formatSyncOffsetLabel(next);
        updateSyncedLyricsHighlight(getAudioCurrentTime());
      };
      if ($('mLyricsOffMinusBtn')) $('mLyricsOffMinusBtn').onclick = () => bumpModalOffset(-0.5);
      if ($('mLyricsOffPlusBtn')) $('mLyricsOffPlusBtn').onclick = () => bumpModalOffset(0.5);
    } else {
      stopLyricsAnimationLoop();
    }
    $('mLyricsCloseBtn').onclick = closeModal;
    if ($('mLyricsRefreshBtn')) {
      $('mLyricsRefreshBtn').onclick = async () => {
        state.lyrics.loading = true;
        draw();
        await loadTrackLyrics(track, true);
        draw();
        if (state.lyrics.mobileOpen) renderMobileLyricsPanel();
      };
    }
    if ($('mLyricsToggleEditBtn')) {
      $('mLyricsToggleEditBtn').onclick = () => { editMode = !editMode; draw(); };
    }
    if ($('mLyricsSaveBtn')) {
      $('mLyricsSaveBtn').onclick = async () => {
        const raw = ($('mLyricsEditArea') && $('mLyricsEditArea').value) || '';
        const isLrc = /\[\d{1,3}:\d{2}(?:\.\d{1,3})?\]/.test(raw);
        const plain = raw.replace(/\[\d{1,3}:\d{2}(?:\.\d{1,3})?\]/g, '').trim();
        await api(`/api/tracks/${track.id}/lyrics`, {
          method: 'POST',
          body: {
            plain_lyrics: plain || raw.trim(),
            synced_lyrics: isLrc ? raw.trim() : null,
          },
        });
        state.lyrics.key = null;
        await loadTrackLyrics(track, false);
        editMode = false;
        draw();
        if (state.lyrics.mobileOpen) renderMobileLyricsPanel();
        toast('Текст сохранён', 'ok');
      };
    }
  };

  draw();
  if (!startEditing) {
    await loadTrackLyrics(track, false);
    if (!els.modalBackdrop.classList.contains('hidden')) draw();
  }
}

function showModal(html, backdropClass = '') {
  els.modalBackdrop.classList.toggle('is-lyrics', backdropClass === 'is-lyrics');
  els.modalDialog.innerHTML = html;
  els.modalBackdrop.classList.remove('hidden');
}

function closeModal() {
  stopLyricsAnimationLoop();
  els.modalBackdrop.classList.remove('is-lyrics');
  els.modalBackdrop.classList.add('hidden');
  els.modalDialog.innerHTML = '';
}

function openCreatePlaylistModal(defaultKind = 'playlist') {
  const isAlb = defaultKind === 'album';
  showModal(`
    <div class="modal-title">${isAlb ? 'Новый альбом' : 'Новый плейлист'}</div>
    <div class="modal-field">
      <label>Тип коллекции</label>
      <select class="select-input" id="mPlKind">
        <option value="playlist" ${!isAlb ? 'selected' : ''}>Плейлист</option>
        <option value="album" ${isAlb ? 'selected' : ''}>Альбом</option>
      </select>
    </div>
    <div class="modal-field">
      <label>Название</label>
      <input class="text-input" id="mPlName" placeholder="${isAlb ? 'Название альбома' : 'Любимая музыка'}" />
    </div>
    <div class="modal-field">
      <label>Исполнитель / Автор</label>
      <input class="text-input" id="mPlAuthor" placeholder="${isAlb ? 'Имя артиста' : 'Вы'}" />
    </div>
    <div class="modal-field">
      <label>Год или описание</label>
      <input class="text-input" id="mPlDesc" placeholder="Необязательно" />
    </div>
    <div class="modal-actions">
      <button class="pill-secondary" id="mCancelBtn">Отмена</button>
      <button class="pill-cta" id="mCreateBtn">Создать</button>
    </div>
  `);
  $('mCancelBtn').onclick = closeModal;
  $('mCreateBtn').onclick = async () => {
    const name = $('mPlName').value.trim();
    if (!name) return toast('Укажите название', 'err');
    const kind = $('mPlKind').value === 'album' ? 'album' : 'playlist';
    const desc = $('mPlDesc').value.trim();
    const release_year = /^\d{4}$/.test(desc) ? desc : null;
    const pl = await api('/api/playlists', {
      method: 'POST',
      body: {
        name,
        description: release_year ? '' : desc,
        author: $('mPlAuthor').value.trim() || 'Вы',
        kind,
        release_year,
      },
    });
    closeModal();
    await loadPlaylists();
    await switchView('playlist', pl.id);
    toast(kind === 'album' ? 'Альбом создан' : 'Плейлист создан', 'ok');
  };
}

function openEditPlaylistModal(pl) {
  showModal(`
    <div class="modal-title">${pl.kind === 'album' ? 'Редактировать альбом' : 'Редактировать плейлист'}</div>
    <div class="modal-field">
      <label>Тип</label>
      <select class="select-input" id="mPlEditKind">
        <option value="playlist" ${pl.kind !== 'album' ? 'selected' : ''}>Плейлист</option>
        <option value="album" ${pl.kind === 'album' ? 'selected' : ''}>Альбом</option>
      </select>
    </div>
    <div class="modal-field">
      <label>Название</label>
      <input class="text-input" id="mPlEditName" value="${esc(pl.name)}" />
    </div>
    <div class="modal-field">
      <label>Исполнитель / Автор</label>
      <input class="text-input" id="mPlEditAuthor" value="${esc(pl.author || 'Вы')}" />
    </div>
    <div class="modal-field">
      <label>Описание</label>
      <input class="text-input" id="mPlEditDesc" value="${esc(sanitizePlaylistDesc(pl.description))}" />
    </div>
    <div class="modal-actions">
      <button class="pill-secondary" id="mCancelBtn">Отмена</button>
      <button class="pill-cta" id="mSavePlBtn">Сохранить</button>
    </div>
  `);
  $('mCancelBtn').onclick = closeModal;
  $('mSavePlBtn').onclick = async () => {
    await api(`/api/playlists/${pl.id}`, {
      method: 'PATCH',
      body: {
        name: $('mPlEditName').value.trim(),
        description: $('mPlEditDesc').value.trim(),
        author: $('mPlEditAuthor').value.trim(),
        kind: $('mPlEditKind').value,
      },
    });
    closeModal();
    await loadPlaylists();
    await renderPlaylistView();
    toast('Сохранено', 'ok');
  };
}

function openEditTrackModal(tr) {
  showModal(`
    <div class="modal-title">Редактировать трек</div>
    <div class="modal-field">
      <label>Название</label>
      <input class="text-input" id="mTrTitle" value="${esc(tr.title)}" />
    </div>
    <div class="modal-field">
      <label>Исполнитель</label>
      <input class="text-input" id="mTrArtist" value="${esc(tr.artist)}" />
    </div>
    <div class="modal-actions">
      <button class="pill-secondary" id="mCancelBtn">Отмена</button>
      <button class="pill-cta" id="mSaveTrBtn">Сохранить</button>
    </div>
  `);
  $('mCancelBtn').onclick = closeModal;
  $('mSaveTrBtn').onclick = async () => {
    await api(`/api/tracks/${tr.id}`, {
      method: 'PATCH',
      body: {
        title: $('mTrTitle').value.trim(),
        artist: $('mTrArtist').value.trim(),
      },
    });
    closeModal();
    await reloadCurrentView();
    toast('Данные трека обновлены', 'ok');
  };
}

function openSwitchSourceModal(tr) {
  showModal(`
    <div class="modal-title">Источник: ${esc(tr.title)}</div>
    <div class="input-row" style="margin-bottom:12px">
      <input class="text-input grow" id="mSrcQuery" value="${esc(`${tr.artist} ${tr.title}`)}" />
      <button class="pill-cta" id="mSrcFindBtn">Найти</button>
    </div>
    <div class="search-results-list" id="mSrcResults" style="max-height:360px;overflow-y:auto"></div>
    <div class="modal-actions">
      <button class="pill-secondary" id="mSrcCloseBtn">Закрыть</button>
    </div>
  `);
  $('mSrcCloseBtn').onclick = closeModal;
  const doSearch = async () => {
    const q = $('mSrcQuery').value.trim();
    const box = $('mSrcResults');
    box.innerHTML = '<div style="padding:12px;color:var(--text-secondary)">Поиск вариантов...</div>';
    try {
      const res = await api(`/api/media/search?q=${encodeURIComponent(q)}&platform=all&page=1&limit=8`);
      const list = res.items || [];
      box.innerHTML = list
        .map((it, i) => `
          <div class="search-result-card">
            <img class="result-thumb" src="${esc(extThumbSrc(it.thumbnail))}" alt="" />
            <div class="result-meta">
              <div class="result-title">${esc(it.title)}</div>
              <div class="result-sub">${esc(it.artist)} · ${fmtMs(it.duration_ms)} ${sourceBadge(it.platform)}</div>
            </div>
            <button class="pill-cta" data-pick-src="${i}">Выбрать</button>
          </div>
        `)
        .join('');
      box.querySelectorAll('[data-pick-src]').forEach((btn) => {
        btn.onclick = async () => {
          const picked = list[Number(btn.dataset.pickSrc)];
          const updated = await api(`/api/tracks/${tr.id}/source`, {
            method: 'POST',
            body: {
              platform: picked.platform,
              source_url: picked.source_url,
              source_id: picked.source_id,
              source_title: picked.source_title,
              duration_ms: picked.duration_ms,
              thumbnail: picked.thumbnail,
            },
          });
          if (updated && updated.id) applyRefreshedTrackMeta(updated);
          closeModal();
          await reloadCurrentView();
          const cur = state.player.currentTrack;
          if (cur && !cur.isExternal && cur.id === tr.id && (state.player.playing || state.player.wantPlaying)) {
            syncNativeIosQueue(true);
            playCurrentCursor();
          } else {
            syncNativeIosQueue(true);
          }
          toast('Источник заменён', 'ok');
        };
      });
    } catch (err) {
      box.innerHTML = `<div style="padding:12px;color:var(--danger)">${esc(err.message)}</div>`;
    }
  };
  $('mSrcFindBtn').onclick = doSearch;
  doSearch();
}

async function performAppUpdateInstall(info, statusEl, actionBtn) {
  if (info && !info.can_auto_install && info.release_url) {
    window.open(info.release_url, '_blank');
    return;
  }
  if (actionBtn) actionBtn.disabled = true;
  if (statusEl) statusEl.textContent = 'Скачивание обновления...';
  try {
    const res = await api('/api/app/update-install', {
      method: 'POST',
      body: { download_url: info ? info.download_url : null },
    });
    if (res.restarting) {
      if (statusEl) statusEl.textContent = 'Запущен установщик обновления — данные сохранятся, приложение перезапустится.';
      toast('Запущен установщик обновления', 'ok');
    } else if (res.android_installer) {
      if (statusEl) statusEl.textContent = 'Открыт установщик Android. Подтвердите обновление поверх текущей версии.';
      toast('Подтвердите обновление на экране', 'ok');
    } else if (statusEl) {
      statusEl.textContent = 'Обновление готово.';
    }
  } catch (err) {
    if (statusEl) statusEl.textContent = err.message || 'Не удалось загрузить обновление';
    toast(err.message || 'Ошибка обновления', 'err');
  } finally {
    if (actionBtn) actionBtn.disabled = false;
  }
}

function showUpdateAvailableModal(info) {
  if (!info || !info.has_update) return;
  const ver = info.latest_version || '';
  const curVer = info.app_version || '';
  const notes = (info.notes || '').trim() || 'Улучшения стабильности, интерфейса и воспроизведения.';
  const canInstall = !!(info.can_auto_install && info.download_url);

  showModal(`
    <div class="modal-title">Доступно обновление v${esc(ver)}</div>
    <div class="modal-sub">Установлена версия v${esc(curVer)} · Плейлисты, треки и настройки сохранятся</div>
    <div class="update-notes-box">${esc(notes)}</div>
    <div id="mUpdStatusText" style="margin-top:10px;font-size:12.5px;color:var(--text-secondary)"></div>
    <div class="modal-actions" style="margin-top:14px">
      <button class="pill-secondary" id="mUpdLaterBtn">Позже</button>
      <button class="pill-cta" id="mUpdInstallBtn">${canInstall ? `Обновить до v${esc(ver)}` : 'Открыть GitHub Releases'}</button>
    </div>
  `);

  $('mUpdLaterBtn').onclick = () => {
    try { sessionStorage.setItem(`amorik_skip_ver_${ver}`, '1'); } catch {}
    closeModal();
  };
  $('mUpdInstallBtn').onclick = () => performAppUpdateInstall(info, $('mUpdStatusText'), $('mUpdInstallBtn'));
}

async function checkUpdatesOnLaunch() {
  if (isIosPlatform()) return;
  try {
    const info = await api('/api/app/update-check');
    if (!info || !info.has_update) return;
    state.latestUpdateInfo = info;
    const skipKey = `amorik_skip_ver_${info.latest_version}`;
    if (sessionStorage.getItem(skipKey) === '1') return;
    if (els.modalBackdrop && !els.modalBackdrop.classList.contains('hidden')) return;
    showUpdateAvailableModal(info);
  } catch {}
}

async function openSettingsModal(initialTab = 'appearance') {
  try {
    const s = await api('/api/settings');
    applySettingsPayload(s);
  } catch {}

  const s = state.serverSettings || {};
  const isIos = isIosPlatform();
  const isAndroid = !isIos && (s.platform === 'android' || Boolean(window.AmorikNative));
  const isMobileNative = isIos || isAndroid;
  const iosDisplayVer = (window.AmorikNative && window.AmorikNative.appVersion) || s.version || '2.2.0';
  const cc = state.prefs.customColors;
  const dlFormat = s.download_format || 'mp3';
  const exportToMusic = typeof s.export_to_music === 'boolean' ? s.export_to_music : true;
  const autoCacheFrequent = typeof s.auto_cache_frequent === 'boolean' ? s.auto_cache_frequent : true;
  let activeTab = initialTab;
  let latestUpdateInfo = state.latestUpdateInfo;
  let statsData = null;
  let statsLoading = initialTab === 'stats';
  let statsError = null;
  let statsResetArmed = false;

  const loadStats = async () => {
    statsLoading = true;
    statsError = null;
    if (activeTab === 'stats') render();
    try {
      statsData = await api('/api/stats');
    } catch (err) {
      statsError = err.message || 'Не удалось загрузить статистику';
    } finally {
      statsLoading = false;
      if (activeTab === 'stats') render();
    }
  };

  const render = () => {
    showModal(`
      <div class="modal-title">Настройки AmorikFM (${isIos ? `iPhone / iOS · v${esc(iosDisplayVer)}` : isAndroid ? 'Android' : 'ПК'})</div>
      <div class="modal-tabs">
        <button class="modal-tab ${activeTab === 'appearance' ? 'active' : ''}" data-stab="appearance">Оформление</button>
        <button class="modal-tab ${activeTab === 'playback' ? 'active' : ''}" data-stab="playback">Звук и загрузка</button>
        <button class="modal-tab ${activeTab === 'stats' ? 'active' : ''}" data-stab="stats">Статистика</button>
        <button class="modal-tab ${activeTab === 'system' ? 'active' : ''}" data-stab="system">Система и перенос</button>
      </div>

      ${activeTab === 'appearance' ? `
        <div class="modal-field">
          <label>Стиль оформления</label>
          <div class="surface-grid">
            ${SURFACE_STYLES.map((st) => `
              <button class="surface-style-btn ${state.prefs.surfaceStyle === st.id ? 'active' : ''}" data-surface-id="${st.id}">
                <span class="surface-style-name">${esc(st.name)}</span>
                <span class="surface-style-desc">${esc(st.desc)}</span>
              </button>
            `).join('')}
          </div>
        </div>

        <div class="modal-field">
          <label>Цветовая тема</label>
          <div class="theme-grid">
            ${THEMES.map((t) => `
              <button class="theme-swatch-btn ${state.prefs.theme === t.id ? 'active' : ''}" data-theme-id="${t.id}">
                <span class="swatch-dot" style="background:${t.color}"></span>
                <span>${esc(t.name)}</span>
              </button>
            `).join('')}
          </div>
          <div class="custom-colors-grid ${state.prefs.theme === 'custom' ? '' : 'hidden'}" id="customColorsPanel">
            <label class="color-pick-item">
              <input type="color" id="ccAccent" value="${esc(cc.accent)}" />
              <span>Акцент</span>
            </label>
            <label class="color-pick-item">
              <input type="color" id="ccBase" value="${esc(cc.bg_base)}" />
              <span>Фон панелей</span>
            </label>
            <label class="color-pick-item">
              <input type="color" id="ccElev" value="${esc(cc.bg_elevated)}" />
              <span>Карточки</span>
            </label>
            <label class="color-pick-item">
              <input type="color" id="ccText" value="${esc(cc.text_primary)}" />
              <span>Текст</span>
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div>
            <div class="setting-row-title">Фоновое изображение</div>
            <div class="setting-row-desc">Показывается на фоне интерфейса и автоматически скрывается во время видеофона</div>
          </div>
          <div style="display:flex;gap:8px">
            <button class="pill-secondary" id="sUploadBgBtn">Выбрать</button>
            ${state.customBgUrl ? '<button class="pill-secondary pill-danger" id="sRemoveBgBtn">Убрать</button>' : ''}
          </div>
        </div>

        <div class="setting-row">
          <div>
            <div class="setting-row-title">Эффект матового стекла</div>
            <div class="setting-row-desc">Полупрозрачные панели с размытием поверх видео или своей картинки</div>
          </div>
          <input type="checkbox" class="switch-input" id="sGlassBlur" ${state.prefs.glassBlur ? 'checked' : ''} />
        </div>
      ` : ''}

      ${activeTab === 'playback' ? `
        <div class="setting-row">
          <div>
            <div class="setting-row-title">Постоянный уровень громкости</div>
            <div class="setting-row-desc">Выравнивает громкость всех треков, чтобы не было резких перепадов между YouTube, SoundCloud и файлами</div>
          </div>
          <input type="checkbox" class="switch-input" id="sLoudnessNorm" ${state.prefs.loudnessNorm ? 'checked' : ''} />
        </div>

        <div class="setting-row">
          <div>
            <div class="setting-row-title">Формат скачивания треков</div>
            <div class="setting-row-desc">MP3 320 кбит/с — универсальный для любых плееров, FLAC — максимальное качество без потерь (больше размер)</div>
          </div>
          <select class="select-input" id="sDownloadFormat">
            <option value="mp3" ${dlFormat === 'mp3' ? 'selected' : ''}>MP3 (320 kbps)</option>
            <option value="flac" ${dlFormat === 'flac' ? 'selected' : ''}>FLAC (Lossless)</option>
            <option value="original" ${dlFormat === 'original' ? 'selected' : ''}>Оригинал (быстрее)</option>
          </select>
        </div>

        <div class="setting-row">
          <div>
            <div class="setting-row-title">Сохранять в папку «Музыка»</div>
            <div class="setting-row-desc">${isIos ? 'Автоматически копировать скачанные треки в приложение «Файлы» (AmorikFM)' : isAndroid ? 'Автоматически копировать скачанные треки с обложкой в Music/AmorikFM на телефоне' : 'Автоматически сохранять готовые файлы с обложкой и тегами в Музыка\\AmorikFM'}</div>
          </div>
          <input type="checkbox" class="switch-input" id="sExportToMusic" ${exportToMusic ? 'checked' : ''} />
        </div>

        <div class="setting-row">
          <div>
            <div class="setting-row-title">Автоскачивание частых треков</div>
            <div class="setting-row-desc">Автоматически сохранять трек офлайн после 3 прослушиваний</div>
          </div>
          <input type="checkbox" class="switch-input" id="sAutoCacheFrequent" ${autoCacheFrequent ? 'checked' : ''} />
        </div>

        <div class="setting-row">
          <div>
            <div class="setting-row-title">Автоскачивание сразу при добавлении</div>
            <div class="setting-row-desc">Если выключено, новые треки играют потоково, а скачать можно вручную</div>
          </div>
          <input type="checkbox" class="switch-input" id="sAutoDownload" ${state.prefs.autoDownload ? 'checked' : ''} />
        </div>

        <div class="setting-row">
          <div>
            <div class="setting-row-title">Скачивать видеофоны вместе с треками</div>
            <div class="setting-row-desc">Сохранять клипы для офлайн-видеофона при скачивании треков и плейлистов</div>
          </div>
          <input type="checkbox" class="switch-input" id="sAutoDownloadVideo" ${state.prefs.autoDownloadVideo ? 'checked' : ''} />
        </div>

        <div class="setting-row">
          <div>
            <div class="setting-row-title">Режим быстродействия</div>
            <div class="setting-row-desc">${isMobileNative ? 'Отключает размытие стекла, анимации и видеофон для экономии заряда телефона' : 'Отключает размытие стекла, анимации и видеофон для снижения нагрузки на ПК'}</div>
          </div>
          <input type="checkbox" class="switch-input" id="sPerfMode" ${state.prefs.perfMode ? 'checked' : ''} />
        </div>

        <div class="setting-row">
          <div>
            <div class="setting-row-title">Экономия трафика</div>
            <div class="setting-row-desc">Не загружает видеофоны из сети при слабом интернете, сохраняя локальные клипы</div>
          </div>
          <input type="checkbox" class="switch-input" id="sDataSaver" ${state.prefs.dataSaver ? 'checked' : ''} />
        </div>

        <div class="setting-row">
          <div>
            <div class="setting-row-title">Видеофон для YouTube</div>
            <div class="setting-row-desc">Отображение видеоряда позади интерфейса со стеклом</div>
          </div>
          <select class="select-input" id="sVideoBgMode">
            <option value="auto" ${state.prefs.videoBgMode === 'auto' ? 'selected' : ''}>Для клипов</option>
            <option value="always" ${state.prefs.videoBgMode === 'always' ? 'selected' : ''}>Всегда</option>
            <option value="off" ${state.prefs.videoBgMode === 'off' ? 'selected' : ''}>Выключен</option>
          </select>
        </div>

        <div class="setting-row" style="border-bottom:none">
          <div>
            <div class="setting-row-title">Локальный кэш</div>
            <div class="setting-row-desc">Аудио: ${s.audio_cache_mb || 0} МБ · Видео: ${s.video_cache_mb || 0} МБ</div>
          </div>
          <button class="pill-secondary" id="sClearVideoBtn">Очистить кэш видео</button>
        </div>
      ` : ''}

      ${activeTab === 'system' ? `
        ${!isMobileNative ? `
          <div class="setting-row">
            <div>
              <div class="setting-row-title">Автозапуск Windows</div>
              <div class="setting-row-desc">Открывать AmorikFM при входе в систему (в одном окне)</div>
            </div>
            <input type="checkbox" class="switch-input" id="sAutostart" ${s.autostart ? 'checked' : ''} />
          </div>

          ${typeof s.minimize_to_tray === 'boolean' ? `
            <div class="setting-row">
              <div>
                <div class="setting-row-title">Сворачивать в трей при закрытии</div>
                <div class="setting-row-desc">Продолжать воспроизведение в системном трее Windows; повторный запуск откроет это окно</div>
              </div>
              <input type="checkbox" class="switch-input" id="sMinimizeToTray" ${s.minimize_to_tray ? 'checked' : ''} />
            </div>
          ` : ''}
        ` : ''}

        <div class="setting-row">
          <div>
            <div class="setting-row-title">Папка с музыкой (MP3 / M4A)</div>
            <div class="setting-row-desc">${esc(s.music_dir || (isIos ? 'Файлы → На iPhone → AmorikFM' : isAndroid ? 'Music/AmorikFM (системная папка Музыка)' : 'Музыка\\AmorikFM'))}</div>
          </div>
          ${!isMobileNative ? '<button class="pill-secondary" id="sOpenMusicFolderBtn">Открыть папку</button>' : `<span style="font-size:12px;color:var(--text-secondary)">${isIos ? 'Файлы' : 'MediaStore'}</span>`}
        </div>

        <div class="setting-row">
          <div>
            <div class="setting-row-title">Перенос медиатеки на другое устройство</div>
            <div class="setting-row-desc">Экспорт и импорт плейлистов, лайков и темы через обычный файл JSON</div>
          </div>
          <button class="pill-cta" id="sOpenTransferBtn">Открыть перенос</button>
        </div>

        ${!isIos ? `
          <div class="setting-row setting-row-col">
            <div>
              <div class="setting-row-title">Обновление с GitHub (v${esc(s.version || '2.2.0')})</div>
              <div class="setting-row-desc" id="sUpdateStatus">Плейлисты, треки и кэш сохраняются при обновлении</div>
            </div>
            <div class="setting-row-actions">
              <button class="pill-secondary" id="sCheckUpdateBtn">Проверить</button>
              <button class="pill-cta ${latestUpdateInfo && latestUpdateInfo.has_update ? '' : 'hidden'}" id="sInstallUpdateBtn">${latestUpdateInfo && latestUpdateInfo.has_update ? `Обновить до v${esc(latestUpdateInfo.latest_version || '')}` : 'Обновить'}</button>
            </div>
            ${latestUpdateInfo && latestUpdateInfo.has_update && latestUpdateInfo.notes ? `<div class="update-notes-box" id="sUpdateNotesBox">${esc(latestUpdateInfo.notes)}</div>` : '<div class="update-notes-box hidden" id="sUpdateNotesBox"></div>'}
          </div>
        ` : ''}

        <div class="setting-row" style="border-bottom:none">
          <div>
            <div class="setting-row-title">Исправление обложек</div>
            <div class="setting-row-desc">Восстановить индивидуальные обложки для треков из Spotify без потери данных</div>
          </div>
          <button class="pill-secondary" id="sRepairCoversBtn">Исправить</button>
        </div>
      ` : ''}

      ${activeTab === 'stats' ? `
        ${statsLoading && !statsData ? `
          <div style="padding:26px;text-align:center;color:var(--text-secondary)">Загрузка локальной статистики...</div>
        ` : statsError ? `
          <div style="padding:18px;text-align:center;color:var(--text-secondary)">
            <div>${esc(statsError)}</div>
            <button class="pill-secondary" id="sRetryStatsBtn" style="margin-top:10px">Повторить</button>
          </div>
        ` : (() => {
          const st = statsData || {};
          const topTracks = Array.isArray(st.top_tracks) ? st.top_tracks : [];
          const topArtists = Array.isArray(st.top_artists) ? st.top_artists : [];
          return `
            <div class="stats-summary-grid">
              <div class="stats-card">
                <div class="stats-card-val">${Number(st.total_plays || 0)}</div>
                <div class="stats-card-lbl">Всего прослушиваний</div>
              </div>
              <div class="stats-card">
                <div class="stats-card-val">${esc(fmtListenDuration(st.total_listened_ms || 0))}</div>
                <div class="stats-card-lbl">Время с музыкой</div>
              </div>
              <div class="stats-card">
                <div class="stats-card-val">${Number(st.played_tracks || 0)} / ${Number(st.total_tracks || 0)}</div>
                <div class="stats-card-lbl">Слушали треков</div>
              </div>
            </div>

            ${topArtists.length ? `
              <div class="stats-section-title">Любимые исполнители</div>
              <div class="stats-artists-wrap">
                ${topArtists.slice(0, 8).map((a) => `
                  <span class="stats-artist-chip">
                    <strong>${esc(a.artist)}</strong>
                    <span style="color:var(--text-secondary)">${Number(a.play_count || 0)} · ${esc(fmtListenDuration(a.listened_ms || 0))}</span>
                  </span>
                `).join('')}
              </div>
            ` : ''}

            <div class="stats-section-title">Самые прослушиваемые треки</div>
            ${topTracks.length ? `
              <div class="stats-list">
                ${topTracks.map((t, i) => {
                  const cov = coverSrc(t);
                  const plays = Number(t.play_count || 0);
                  const timeStr = fmtListenDuration(t.listened_ms || 0);
                  return `
                    <div class="stats-row" data-stat-idx="${i}">
                      <div class="stats-rank">${i + 1}</div>
                      ${cov
                        ? `<img class="stats-cover" src="${esc(cov)}" alt="" loading="lazy" />`
                        : `<div class="stats-cover" style="display:flex;align-items:center;justify-content:center;color:var(--text-secondary)"><svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/></svg></div>`
                      }
                      <div class="stats-meta">
                        <div class="stats-title">${esc(t.title)}</div>
                        <div class="stats-sub">${esc(t.artist)}</div>
                      </div>
                      <div class="stats-count">
                        <div>${plays} просл.</div>
                        ${Number(t.listened_ms || 0) > 0 ? `<div class="stats-time">${esc(timeStr)}</div>` : ''}
                      </div>
                    </div>
                  `;
                }).join('')}
              </div>
            ` : `
              <div style="padding:18px 10px;text-align:center;color:var(--text-secondary);font-size:13px">
                Статистика пока пуста — включите треки, и здесь появятся ваши самые частые песни.
              </div>
            `}

            <div class="setting-row" style="border-bottom:none;margin-top:8px">
              <div>
                <div class="setting-row-title">Локальная статистика</div>
                <div class="setting-row-desc">Хранится только на этом устройстве</div>
              </div>
              <button class="pill-secondary pill-danger" id="sResetStatsBtn">${statsResetArmed ? 'Точно сбросить?' : 'Сбросить'}</button>
            </div>
          `;
        })()}
      ` : ''}

      <div class="modal-actions">
        <button class="pill-cta" id="sCloseModalBtn">Готово</button>
      </div>
    `);

    document.querySelectorAll('[data-stab]').forEach((b) => {
      b.onclick = () => {
        activeTab = b.dataset.stab;
        statsResetArmed = false;
        if (activeTab === 'stats' && !statsData && !statsLoading) loadStats();
        render();
      };
    });
    $('sCloseModalBtn').onclick = closeModal;

    if (activeTab === 'appearance') {
      document.querySelectorAll('[data-surface-id]').forEach((btn) => {
        btn.onclick = async () => {
          state.prefs.surfaceStyle = btn.dataset.surfaceId;
          if (state.prefs.surfaceStyle === 'glass') state.prefs.glassBlur = true;
          applyVisualPrefs();
          render();
          await saveServerSettings({ surface_style: state.prefs.surfaceStyle, glass_blur: state.prefs.glassBlur });
        };
      });
      document.querySelectorAll('[data-theme-id]').forEach((btn) => {
        btn.onclick = async () => {
          state.prefs.theme = btn.dataset.themeId;
          applyVisualPrefs();
          render();
          await saveServerSettings({ theme: state.prefs.theme });
        };
      });

      const onColorChange = async () => {
        state.prefs.customColors = {
          accent: $('ccAccent').value,
          bg_base: $('ccBase').value,
          bg_elevated: $('ccElev').value,
          text_primary: $('ccText').value,
        };
        applyVisualPrefs();
        await saveServerSettings({ theme: 'custom', custom_colors: state.prefs.customColors });
      };
      ['ccAccent', 'ccBase', 'ccElev', 'ccText'].forEach((id) => {
        const el = $(id);
        if (el) el.onchange = onColorChange;
      });

      $('sUploadBgBtn').onclick = () => els.customBgInput.click();
      const remBg = $('sRemoveBgBtn');
      if (remBg) {
        remBg.onclick = async () => {
          const upd = await api('/api/settings/background', { method: 'DELETE' });
          applySettingsPayload(upd);
          render();
          toast('Фоновое изображение удалено', 'ok');
        };
      }
      $('sGlassBlur').onchange = async (e) => {
        state.prefs.glassBlur = e.target.checked;
        applyVisualPrefs();
        await saveServerSettings({ glass_blur: state.prefs.glassBlur });
      };
    }

    if (activeTab === 'playback') {
      $('sLoudnessNorm').onchange = async (e) => {
        state.prefs.loudnessNorm = e.target.checked;
        applyVisualPrefs();
        applyTrackLoudnessGain(state.player.currentTrack);
        await saveServerSettings({ loudness_normalization: state.prefs.loudnessNorm });
      };
      $('sDownloadFormat').onchange = async (e) => {
        await saveServerSettings({ download_format: e.target.value });
        toast(`Формат сохранения: ${e.target.value.toUpperCase()}`, 'ok');
      };
      $('sExportToMusic').onchange = async (e) => {
        await saveServerSettings({ export_to_music: e.target.checked });
      };
      $('sAutoCacheFrequent').onchange = async (e) => {
        await saveServerSettings({ auto_cache_frequent: e.target.checked });
      };
      $('sPerfMode').onchange = async (e) => {
        state.prefs.perfMode = e.target.checked;
        applyVisualPrefs();
        await saveServerSettings({ perf_mode: state.prefs.perfMode });
        if (!state.prefs.perfMode && state.player.currentTrack) {
          setupTrackVideoBackground(state.player.currentTrack);
        } else {
          clearBgVideo();
        }
      };
      $('sDataSaver').onchange = async (e) => {
        state.prefs.dataSaver = e.target.checked;
        applyVisualPrefs();
        await saveServerSettings({ data_saver: state.prefs.dataSaver });
        if (state.player.currentTrack) setupTrackVideoBackground(state.player.currentTrack);
      };
      $('sAutoDownload').onchange = async (e) => {
        state.prefs.autoDownload = e.target.checked;
        applyVisualPrefs();
        await saveServerSettings({ auto_download: state.prefs.autoDownload });
      };
      $('sAutoDownloadVideo').onchange = async (e) => {
        state.prefs.autoDownloadVideo = e.target.checked;
        applyVisualPrefs();
        await saveServerSettings({ auto_download_video: state.prefs.autoDownloadVideo });
      };
      $('sVideoBgMode').onchange = async (e) => {
        state.prefs.videoBgMode = e.target.value;
        applyVisualPrefs();
        await saveServerSettings({ video_bg_mode: state.prefs.videoBgMode });
        if (state.player.currentTrack) setupTrackVideoBackground(state.player.currentTrack);
      };
      $('sClearVideoBtn').onclick = async () => {
        const res = await api('/api/settings/clear-video-cache', { method: 'POST' });
        const fresh = await api('/api/settings');
        applySettingsPayload(fresh);
        render();
        toast(`Удалено файлов видеокэша: ${res.removed || 0}`, 'ok');
      };
    }

    if (activeTab === 'system') {
      const autoChk = $('sAutostart');
      if (autoChk) {
        autoChk.onchange = async (e) => {
          await saveServerSettings({ autostart: e.target.checked });
        };
      }
      const trayChk = $('sMinimizeToTray');
      if (trayChk) {
        trayChk.onchange = async (e) => {
          await saveServerSettings({ minimize_to_tray: e.target.checked });
        };
      }
      const openDirBtn = $('sOpenMusicFolderBtn');
      if (openDirBtn) {
        openDirBtn.onclick = async () => {
          try {
            await api('/api/app/open-music-folder', { method: 'POST' });
          } catch (err) {
            toast(err.message || 'Не удалось открыть папку', 'err');
          }
        };
      }
      $('sOpenTransferBtn').onclick = openTransferModal;

      const chkUpdBtn = $('sCheckUpdateBtn');
      if (chkUpdBtn) {
        chkUpdBtn.onclick = async () => {
          const st = $('sUpdateStatus');
          const instBtn = $('sInstallUpdateBtn');
          const notesBox = $('sUpdateNotesBox');
          chkUpdBtn.disabled = true;
          st.textContent = 'Проверка обновлений на GitHub...';
          try {
            const info = await api('/api/app/update-check');
            latestUpdateInfo = info;
            state.latestUpdateInfo = info;
            if (info.has_update) {
              if (info.can_auto_install && info.download_url) {
                st.textContent = `Доступна версия v${info.latest_version}`;
                instBtn.textContent = `Обновить до v${info.latest_version}`;
              } else {
                st.textContent = `Версия v${info.latest_version} ещё собирается или недоступна напрямую`;
                instBtn.textContent = 'Открыть GitHub Releases';
              }
              if (notesBox) {
                const txt = (info.notes || '').trim();
                notesBox.textContent = txt;
                notesBox.classList.toggle('hidden', !txt);
              }
              instBtn.classList.remove('hidden');
            } else {
              st.textContent = `Установлена актуальная версия v${info.app_version || '2.2.0'}`;
              instBtn.classList.add('hidden');
              if (notesBox) notesBox.classList.add('hidden');
            }
          } catch (err) {
            st.textContent = err.message || 'Не удалось проверить GitHub';
            instBtn.classList.add('hidden');
          } finally {
            chkUpdBtn.disabled = false;
          }
        };
      }

      const instUpdBtn = $('sInstallUpdateBtn');
      if (instUpdBtn) {
        instUpdBtn.onclick = () => performAppUpdateInstall(latestUpdateInfo, $('sUpdateStatus'), $('sInstallUpdateBtn'));
      }

      $('sRepairCoversBtn').onclick = async () => {
        const btn = $('sRepairCoversBtn');
        btn.disabled = true;
        btn.textContent = 'Проверка...';
        try {
          const res = await api('/api/app/repair-covers', { method: 'POST' });
          await loadPlaylists();
          await reloadCurrentView();
          toast(`Обложки обновлены: ${res.repaired || 0}`, 'ok');
        } catch (err) {
          toast(err.message || 'Ошибка восстановления обложек', 'err');
        } finally {
          btn.disabled = false;
          btn.textContent = 'Исправить';
        }
      };
    }

    if (activeTab === 'stats') {
      const retryBtn = $('sRetryStatsBtn');
      if (retryBtn) retryBtn.onclick = loadStats;
      document.querySelectorAll('.stats-row[data-stat-idx]').forEach((row) => {
        row.onclick = () => {
          const idx = Number(row.dataset.statIdx);
          const list = (statsData && Array.isArray(statsData.top_tracks)) ? statsData.top_tracks : [];
          if (list[idx]) {
            setQueueAndPlay(list, idx, { view: 'all', playlistId: null });
            closeModal();
          }
        };
      });
      const resetBtn = $('sResetStatsBtn');
      if (resetBtn) {
        resetBtn.onclick = async () => {
          if (!statsResetArmed) {
            statsResetArmed = true;
            resetBtn.textContent = 'Точно сбросить?';
            setTimeout(() => {
              if (statsResetArmed) {
                statsResetArmed = false;
                if ($('sResetStatsBtn')) $('sResetStatsBtn').textContent = 'Сбросить';
              }
            }, 4000);
            return;
          }
          statsResetArmed = false;
          try {
            await api('/api/stats/reset', { method: 'POST' });
            statsData = null;
            toast('Локальная статистика сброшена', 'ok');
            await loadStats();
          } catch (err) {
            toast(err.message || 'Ошибка сброса статистики', 'err');
          }
        };
      }
    }
  };

  if (initialTab === 'stats') loadStats();
  render();
}

// =========================================================================
// Albums Search & Preview + Self-Contained QR / amorikfm:// Sharing
// =========================================================================

async function importAlbumFromUrl(alb) {
  if (!alb || !alb.url) return;
  try {
    state.importJob = {
      job_id: 'pending',
      job_type: 'import',
      label: alb.title || 'Импорт альбома',
      percent: 5,
      status_text: 'Загрузка альбома...',
      done: false,
    };
    renderGlobalJobDock();
    const res = await api('/api/media/import-url', {
      method: 'POST',
      body: {
        url: alb.url,
        playlist_id: null,
        new_playlist_name: alb.title || null,
        auto_cache: state.prefs.autoDownload,
        async_job: true,
      },
    });
    if (res.job_id) {
      pollImportJob(res.job_id);
      toast(`Альбом «${alb.title}» добавляется...`, 'ok');
    } else {
      await loadPlaylists();
      state.importJob = null;
      renderGlobalJobDock();
      toast(`Альбом «${alb.title}» сохранён`, 'ok');
      if (res.playlist_id) await switchView('playlist', res.playlist_id);
    }
  } catch (err) {
    state.importJob = null;
    renderGlobalJobDock();
    toast(err.message || 'Не удалось сохранить альбом', 'err');
  }
}

async function openAlbumPreviewModal(alb) {
  showModal(`
    <div class="modal-title">${esc(alb.title || 'Альбом')}</div>
    <div style="color:var(--text-secondary);font-size:13px;margin-bottom:14px">${esc(alb.artist || '')}${alb.year ? ` · ${esc(alb.year)}` : ''}</div>
    <div style="padding:24px;text-align:center;color:var(--text-secondary)">Загрузка треклиста...</div>
  `);
  try {
    const info = await api('/api/media/inspect', { method: 'POST', body: { url: alb.url } });
    const items = Array.isArray(info.items) ? info.items : [];
    const cov = extThumbSrc(info.cover_url || alb.cover_url);
    showModal(`
      <div style="display:flex;gap:14px;align-items:center;margin-bottom:14px;flex-wrap:wrap">
        ${cov ? `<img src="${esc(cov)}" style="width:84px;height:84px;border-radius:10px;object-fit:cover;flex-shrink:0" alt="" />` : ''}
        <div style="min-width:0;flex:1">
          <div class="album-badge" style="margin-bottom:4px">Альбом</div>
          <div class="modal-title" style="margin:0 0 4px">${esc(info.title || alb.title)}</div>
          <div style="font-size:13px;color:var(--text-secondary)">${esc(info.author || alb.artist)}${(info.release_year || alb.year) ? ` · ${esc(info.release_year || alb.year)}` : ''} · ${pluralTracks(items.length)}</div>
        </div>
      </div>
      <div class="picker-pl-list" style="max-height:280px">
        ${items.map((it, i) => `
          <div class="picker-pl-row" style="cursor:default">
            <span style="min-width:22px;color:var(--text-muted);font-size:12px">${i + 1}</span>
            <div class="picker-pl-meta">
              <div class="picker-pl-name">${esc(it.title)}</div>
              <div class="picker-pl-count">${esc(it.artist)}${it.duration_ms ? ` · ${fmtMs(it.duration_ms)}` : ''}</div>
            </div>
          </div>
        `).join('')}
      </div>
      <div class="modal-actions" style="margin-top:14px">
        <button class="pill-secondary" id="albModalCloseBtn">Закрыть</button>
        <button class="pill-cta" id="albModalSaveBtn">+ Сохранить альбом</button>
      </div>
    `);
    $('albModalCloseBtn').onclick = closeModal;
    $('albModalSaveBtn').onclick = async () => {
      closeModal();
      await importAlbumFromUrl(alb);
    };
  } catch (err) {
    showModal(`
      <div class="modal-title">${esc(alb.title || 'Альбом')}</div>
      <div style="color:var(--danger);font-size:13.5px;margin-bottom:14px">${esc(err.message || 'Не удалось загрузить альбом')}</div>
      <div class="modal-actions"><button class="pill-cta" id="albErrCloseBtn">Закрыть</button></div>
    `);
    $('albErrCloseBtn').onclick = closeModal;
  }
}

function compactTrackShareTuple(t) {
  return [
    String(t.title || '').slice(0, 80),
    String(t.artist || '').slice(0, 60),
    Number(t.duration_ms || 0),
    String(t.source_type || 'youtube').slice(0, 20),
    String(t.source_url || t.spotify_id || ''),
    t.spotify_id ? String(t.spotify_id) : '',
  ];
}

function buildTrackShareLink(tr) {
  const payload = {
    v: 1,
    t: 'tr',
    n: tr.title || '',
    a: tr.artist || '',
    d: tr.duration_ms || 0,
    p: tr.source_type || 'youtube',
    u: tr.source_url || '',
    sid: tr.spotify_id || '',
    c: (tr.cover_remote_url && tr.cover_remote_url.startsWith('http')) ? tr.cover_remote_url : '',
  };
  return `amorikfm://share?d=${window.AmorikQR.encodeBase64Url(JSON.stringify(payload))}`;
}

function buildPlaylistShareLinks(pl) {
  const allTracks = Array.isArray(pl.tracks) ? pl.tracks : [];
  const makeLink = (count) => {
    const payload = {
      v: 1,
      t: 'pl',
      k: pl.kind === 'album' ? 'album' : 'playlist',
      y: pl.release_year || '',
      n: String(pl.name || 'Плейлист').slice(0, 80),
      a: String(pl.author || '').slice(0, 50),
      tr: allTracks.slice(0, count).map(compactTrackShareTuple),
    };
    return `amorikfm://share?d=${window.AmorikQR.encodeBase64Url(JSON.stringify(payload))}`;
  };

  let qrLink = makeLink(allTracks.length);
  let qrCount = allTracks.length;
  if (!window.AmorikQR.canEncode(qrLink)) {
    let lo = 1;
    let hi = Math.min(allTracks.length, 45);
    qrCount = 1;
    while (lo <= hi) {
      const mid = (lo + hi) >> 1;
      const cand = makeLink(mid);
      if (window.AmorikQR.canEncode(cand)) {
        qrCount = mid;
        lo = mid + 1;
      } else {
        hi = mid - 1;
      }
    }
    qrLink = makeLink(qrCount);
  }
  const fullLink = makeLink(Math.min(allTracks.length, 150));
  return { qrLink, fullLink, qrCount, totalCount: allTracks.length };
}

function parseAmorikShareInput(rawInput) {
  let clean = String(rawInput || '').trim();
  if (!clean) throw new Error('Вставьте ссылку amorikfm:// или отсканируйте QR-код');
  if (clean.startsWith('{')) {
    return JSON.parse(clean);
  }
  const b64Match = clean.match(/[?&]d=([A-Za-z0-9_-]+)/) || clean.match(/^AMORIK1:([A-Za-z0-9_-]+)$/i);
  if (b64Match) {
    return JSON.parse(window.AmorikQR.decodeBase64Url(b64Match[1]));
  }
  if (/^https?:\/\/[^/]+\/api\/share\//i.test(clean)) {
    return { _remoteUrl: clean };
  }
  throw new Error('Некорректный формат ссылки AmorikFM');
}

function openShareModal({ type, track, playlist }) {
  if (!window.AmorikQR) return toast('Модуль QR не загружен', 'err');
  let titleText = '';
  let subText = '';
  let qrLink = '';
  let copyLink = '';
  let qrCountNote = '';

  if (type === 'track' && track) {
    titleText = track.title || 'Трек';
    subText = track.artist || '';
    qrLink = buildTrackShareLink(track);
    copyLink = qrLink;
  } else if (playlist) {
    titleText = playlist.name || 'Плейлист';
    subText = `${playlist.kind === 'album' ? 'Альбом' : 'Плейлист'} · ${pluralTracks((playlist.tracks || []).length)}`;
    const built = buildPlaylistShareLinks(playlist);
    qrLink = built.qrLink;
    copyLink = built.fullLink;
    if (built.qrCount < built.totalCount) {
      qrCountNote = `В компактный QR поместились первые ${built.qrCount} из ${built.totalCount} треков; кнопка «Копировать ссылку» передаст ${Math.min(built.totalCount, 150)} треков.`;
    }
  } else {
    return;
  }

  const svg = window.AmorikQR.toSvg(qrLink, 224);
  showModal(`
    <div class="modal-title">Поделиться через AmorikFM</div>
    <div style="font-size:14px;font-weight:700">${esc(titleText)}</div>
    ${subText ? `<div style="font-size:12.5px;color:var(--text-secondary);margin-top:2px">${esc(subText)}</div>` : ''}
    <div class="share-qr-box">
      ${svg ? `<div class="share-qr-frame">${svg}</div>` : '<div style="color:var(--text-secondary)">QR недоступен для слишком длинного списка — скопируйте ссылку ниже</div>'}
      <div style="font-size:12px;color:var(--text-secondary);text-align:center">Откройте в AmorikFM на устройстве друга или наведите камеру / загрузите скриншот QR</div>
      ${qrCountNote ? `<div style="font-size:11.5px;color:var(--accent);text-align:center">${esc(qrCountNote)}</div>` : ''}
    </div>
    <div class="modal-field">
      <label>Прямая ссылка для AmorikFM</label>
      <textarea class="textarea-input share-code-preview" id="shareLinkOut" readonly>${esc(copyLink)}</textarea>
    </div>
    <div class="modal-actions">
      <button class="pill-secondary" id="shareCopyBtn">Копировать ссылку</button>
      ${svg ? '<button class="pill-secondary" id="shareDlPngBtn">Скачать QR PNG</button>' : ''}
      <button class="pill-cta" id="shareCloseBtn">Готово</button>
    </div>
  `);

  $('shareCloseBtn').onclick = closeModal;
  $('shareCopyBtn').onclick = async () => {
    const ok = await copyTextSafe(copyLink);
    toast(ok ? 'Ссылка amorikfm:// скопирована' : 'Не удалось скопировать', ok ? 'ok' : 'err');
  };
  const dlBtn = $('shareDlPngBtn');
  if (dlBtn) {
    dlBtn.onclick = () => {
      const pngUrl = window.AmorikQR.toPngDataUrl(qrLink, 560);
      if (!pngUrl) return;
      const a = document.createElement('a');
      a.href = pngUrl;
      a.download = `amorikfm-qr.png`;
      document.body.appendChild(a);
      a.click();
      a.remove();
    };
  }
}

function hydrateShareTuple(row) {
  return {
    title: row[0] || 'Трек',
    artist: row[1] || 'Неизвестный исполнитель',
    duration_ms: Number(row[2] || 0),
    platform: row[3] || 'youtube',
    source_url: (row[4] && String(row[4]).startsWith('http')) ? row[4] : null,
    source_id: (row[4] && !String(row[4]).startsWith('http')) ? String(row[4]) : '',
    spotify_id: row[5] || null,
    thumbnail: null,
  };
}

async function openImportShareModal(initialStr = '') {
  let decodedObj = null;
  let decodeError = '';

  const tryParse = async (raw) => {
    decodeError = '';
    decodedObj = null;
    const clean = String(raw || '').trim();
    if (!clean) return;
    try {
      let parsed = parseAmorikShareInput(clean);
      if (parsed && parsed._remoteUrl) {
        const resp = await fetch(parsed._remoteUrl);
        if (!resp.ok) throw new Error('Не удалось загрузить данные по ссылке');
        parsed = await resp.json();
      }
      decodedObj = parsed;
    } catch (err) {
      decodeError = err.message || 'Не удалось распознать ссылку';
    }
  };

  if (initialStr) await tryParse(initialStr);

  const renderModal = () => {
    let previewHtml = '';
    if (decodedObj) {
      if (decodedObj.t === 'tr') {
        previewHtml = `
          <div class="glass-card" style="padding:14px;margin-top:10px">
            <div class="album-badge" style="margin-bottom:6px">Трек от друга</div>
            <div style="font-size:16px;font-weight:700">${esc(decodedObj.n || 'Трек')}</div>
            <div style="font-size:13px;color:var(--text-secondary);margin-top:2px">${esc(decodedObj.a || '')}${decodedObj.d ? ` · ${fmtMs(decodedObj.d)}` : ''}</div>
            <div style="display:flex;gap:8px;margin-top:12px;flex-wrap:wrap">
              ${decodedObj.u ? '<button class="pill-cta" id="shPlayTrackBtn">Слушать сейчас</button>' : ''}
              <button class="pill-secondary" id="shSaveTrackBtn">Сохранить в плейлист...</button>
            </div>
          </div>
        `;
      } else if (decodedObj.t === 'pl') {
        const trs = Array.isArray(decodedObj.tr) ? decodedObj.tr.map(hydrateShareTuple) : [];
        previewHtml = `
          <div class="glass-card" style="padding:14px;margin-top:10px">
            <div class="album-badge" style="margin-bottom:6px">${decodedObj.k === 'album' ? 'Альбом от друга' : 'Плейлист от друга'}</div>
            <div style="font-size:16px;font-weight:700">${esc(decodedObj.n || 'Плейлист')}</div>
            <div style="font-size:13px;color:var(--text-secondary);margin-top:2px">${esc(decodedObj.a || '')}${decodedObj.y ? ` · ${esc(decodedObj.y)}` : ''} · ${pluralTracks(trs.length)}</div>
            <div class="picker-pl-list" style="max-height:180px;margin-top:10px">
              ${trs.slice(0, 30).map((t, i) => `
                <div class="picker-pl-row" style="cursor:default">
                  <span style="min-width:20px;color:var(--text-muted);font-size:12px">${i + 1}</span>
                  <div class="picker-pl-meta">
                    <div class="picker-pl-name">${esc(t.title)}</div>
                    <div class="picker-pl-count">${esc(t.artist)}</div>
                  </div>
                </div>
              `).join('')}
            </div>
            <div style="display:flex;gap:8px;margin-top:12px;flex-wrap:wrap">
              <button class="pill-cta" id="shSavePlBtn">Сохранить к себе</button>
            </div>
          </div>
        `;
      }
    }

    showModal(`
      <div class="modal-title">Открыть ссылку или QR-код</div>
      <div class="modal-field">
        <label>Вставьте ссылку от друга (amorikfm://...)</label>
        <textarea class="textarea-input share-code-preview" id="shInputBox" placeholder="amorikfm://share?d=...">${esc(initialStr)}</textarea>
      </div>
      <div class="modal-actions" style="margin-top:6px;margin-bottom:10px">
        <button class="pill-secondary" id="shPickQrImgBtn">Скан QR из фото / камеры</button>
        <button class="pill-cta" id="shParseBtn">Открыть</button>
      </div>
      ${decodeError ? `<div style="color:var(--danger);font-size:13px;margin-top:6px">${esc(decodeError)}</div>` : ''}
      ${previewHtml}
      <div class="modal-actions" style="margin-top:14px">
        <button class="pill-secondary" id="shCloseModalBtn">Закрыть</button>
      </div>
    `);

    $('shCloseModalBtn').onclick = closeModal;
    $('shPickQrImgBtn').onclick = () => {
      state._onQrDecoded = async (text) => {
        initialStr = text;
        await tryParse(text);
        renderModal();
      };
      if (els.qrImageFileInput) els.qrImageFileInput.click();
    };
    $('shParseBtn').onclick = async () => {
      initialStr = $('shInputBox').value.trim();
      await tryParse(initialStr);
      renderModal();
    };

    const playTrBtn = $('shPlayTrackBtn');
    if (playTrBtn && decodedObj && decodedObj.u) {
      playTrBtn.onclick = () => {
        playExternalItem([{
          platform: decodedObj.p || 'youtube',
          source_id: '',
          source_url: decodedObj.u,
          source_title: decodedObj.n || '',
          title: decodedObj.n || 'Трек',
          artist: decodedObj.a || '',
          duration_ms: decodedObj.d || 0,
          thumbnail: decodedObj.c || null,
        }], 0);
        closeModal();
      };
    }

    const saveTrBtn = $('shSaveTrackBtn');
    if (saveTrBtn && decodedObj) {
      saveTrBtn.onclick = () => {
        openAddToPlaylistModal({
          platform: decodedObj.p || 'spotify_import',
          source_id: '',
          source_url: decodedObj.u || null,
          source_title: decodedObj.n || 'Трек',
          title: decodedObj.n || 'Трек',
          artist: decodedObj.a || 'Неизвестный исполнитель',
          duration_ms: Number(decodedObj.d || 0),
          thumbnail: decodedObj.c || null,
          spotify_id: decodedObj.sid || null,
        });
      };
    }

    const savePlBtn = $('shSavePlBtn');
    if (savePlBtn && decodedObj) {
      savePlBtn.onclick = async () => {
        savePlBtn.disabled = true;
        savePlBtn.textContent = 'Сохранение...';
        try {
          const pl = await api('/api/playlists', {
            method: 'POST',
            body: {
              name: decodedObj.n || 'От друга',
              description: '',
              author: decodedObj.a || 'AmorikFM',
              kind: decodedObj.k === 'album' ? 'album' : 'playlist',
              release_year: decodedObj.y || null,
            },
          });
          const trs = Array.isArray(decodedObj.tr) ? decodedObj.tr.map(hydrateShareTuple) : [];
          for (const item of trs) {
            await api(`/api/playlists/${pl.id}/tracks`, {
              method: 'POST',
              body: {
                platform: item.source_url ? item.platform : 'spotify_import',
                source_url: item.source_url,
                source_id: item.source_id,
                source_title: item.title,
                title: item.title,
                artist: item.artist,
                duration_ms: item.duration_ms,
                spotify_id: item.spotify_id,
              },
            }).catch(() => {});
          }
          await loadPlaylists();
          closeModal();
          await switchView('playlist', pl.id);
          toast(`Сохранено: ${pl.name}`, 'ok');
        } catch (err) {
          savePlBtn.disabled = false;
          savePlBtn.textContent = 'Сохранить к себе';
          toast(err.message || 'Ошибка сохранения', 'err');
        }
      };
    }
  };

  renderModal();
}

window.__amorikOnDeepLink = (rawUrl) => {
  if (!rawUrl || typeof rawUrl !== 'string') return;
  const trimmed = rawUrl.trim();
  if (!trimmed.toLowerCase().startsWith('amorikfm://')) return;
  openImportShareModal(trimmed);
};

async function likeCurrentTrack() {
  const tr = state.player.currentTrack;
  if (!tr) return;
  if (!tr.isExternal && tr.id) {
    await toggleTrackLike(tr.id);
    return;
  }
  try {
    const entry = tr.rawEntry || {
      platform: tr.source_type || 'youtube',
      source_url: tr.source_url,
      source_id: tr.source_id,
      source_title: tr.source_title || tr.title,
      title: tr.title,
      artist: tr.artist,
      duration_ms: tr.duration_ms || 0,
      thumbnail: tr.cover_remote_url || null,
    };
    let plId = state.activePlaylistId || (state.playlists[0] && state.playlists[0].id);
    if (!plId) {
      const created = await api('/api/playlists', {
        method: 'POST',
        body: { name: 'Мой плейлист', description: '', author: 'AmorikFM' },
      });
      plId = created.id;
      state.activePlaylistId = plId;
    }
    const res = await api(`/api/playlists/${plId}/tracks`, {
      method: 'POST',
      body: {
        platform: entry.platform,
        source_url: entry.source_url,
        source_id: entry.source_id,
        source_title: entry.source_title,
        title: entry.title,
        artist: entry.artist,
        duration_ms: entry.duration_ms || 0,
        thumbnail: entry.thumbnail || null,
        spotify_id: entry.spotify_id || null,
        auto_cache: false,
      },
    });
    const saved = res.track || res;
    const liked = await api(`/api/tracks/${saved.id}/like`, { method: 'POST', body: { liked: true } });
    const updatedTrack = { ...liked, stream_url: tr.stream_url || liked.stream_url };
    state.player.currentTrack = updatedTrack;
    const idx = state.player.order[state.player.cursor];
    if (idx !== undefined && state.player.queue[idx]) {
      state.player.queue[idx] = updatedTrack;
    }
    updateNowPlayingUI();
    updatePlayButtons();
    renderQueueDrawer();
    await loadPlaylists();
    toast(`Добавлено в Любимое: ${updatedTrack.title}`, 'ok');
  } catch (err) {
    toast(err.message || 'Ошибка', 'err');
  }
}

// =========================================================================
// Event Wiring & Startup
// =========================================================================

function bindEvents() {
  els.navHomeBtn.onclick = () => {
    const hasActive = state.activePlaylistId && state.playlists.some((p) => p.id === state.activePlaylistId);
    const pinned = state.playlists.find((p) => p.is_pinned) || state.playlists[0];
    switchView('playlist', hasActive ? state.activePlaylistId : (pinned ? pinned.id : null));
  };
  els.navFeedBtn.onclick = () => switchView('feed');
  els.navDiscoverBtn.onclick = () => switchView('discover');
  if (els.navAlbumsBtn) els.navAlbumsBtn.onclick = () => switchView('albums');
  if (els.navImportBtn) els.navImportBtn.onclick = () => switchView('import');
  els.navLikedBtn.onclick = () => switchView('liked');
  els.navAllBtn.onclick = () => switchView('all');

  document.querySelectorAll('.mobile-nav-btn[data-mnav]').forEach((btn) => {
    btn.onclick = () => switchView(btn.dataset.mnav);
  });

  els.createPlaylistBtn.onclick = () => openCreatePlaylistModal('playlist');
  els.quickAddMediaBtn.onclick = () => switchView('import');
  els.settingsBtn.onclick = () => openSettingsModal('appearance');
  if (els.openShareCodeBtn) els.openShareCodeBtn.onclick = () => openImportShareModal('');
  els.transferBtn.onclick = openTransferModal;

  if (els.qrImageFileInput) {
    els.qrImageFileInput.onchange = async (e) => {
      const file = e.target.files[0];
      e.target.value = '';
      if (!file) return;
      try {
        let decoded = '';
        if (typeof window.BarcodeDetector === 'function') {
          try {
            const detector = new window.BarcodeDetector({ formats: ['qr_code'] });
            const bmp = await createImageBitmap(file);
            const found = await detector.detect(bmp);
            if (bmp.close) bmp.close();
            if (found && found[0] && found[0].rawValue) decoded = found[0].rawValue;
          } catch {}
        }
        if (!decoded) {
          const fd = new FormData();
          fd.append('file', file);
          const res = await api('/api/share/decode-qr', { method: 'POST', body: fd });
          decoded = res.text || '';
        }
        if (!decoded) throw new Error('QR-код не распознан');
        if (typeof state._onQrDecoded === 'function') {
          await state._onQrDecoded(decoded);
        } else {
          await openImportShareModal(decoded);
        }
      } catch (err) {
        toast(err.message || 'QR-код не найден на изображении', 'err');
      }
    };
  }

  els.profileFileInput.onchange = async (e) => {
    const file = e.target.files[0];
    e.target.value = '';
    if (!file) return;
    try {
      const text = await file.text();
      const parsed = JSON.parse(text);
      await importProfilePayload(parsed, transferOpts.mode, transferOpts.applyTheme);
    } catch (err) {
      toast(err.message || 'Не удалось прочитать файл профиля', 'err');
    }
  };

  els.perfModeBtn.onclick = async () => {
    state.prefs.perfMode = !state.prefs.perfMode;
    applyVisualPrefs();
    await saveServerSettings({ perf_mode: state.prefs.perfMode });
    if (state.prefs.perfMode) clearBgVideo();
    else if (state.player.currentTrack) setupTrackVideoBackground(state.player.currentTrack);
    toast(state.prefs.perfMode ? 'Режим быстродействия включён' : 'Режим быстродействия выключен', 'ok');
  };

  els.uploadLocalBtn.onclick = () => {
    state.uploadTargetPlaylistId = state.activeView === 'playlist' ? state.activePlaylistId : null;
    els.localAudioFileInput.click();
  };

  els.localAudioFileInput.onchange = async (e) => {
    const file = e.target.files[0];
    e.target.value = '';
    if (!file) return;
    const fd = new FormData();
    fd.append('file', file);
    if (state.uploadTargetPlaylistId) fd.append('playlist_id', String(state.uploadTargetPlaylistId));
    try {
      toast('Загрузка аудиофайла...', 'ok');
      const tr = await api('/api/tracks/upload', { method: 'POST', body: fd });
      await loadPlaylists();
      await reloadCurrentView();
      toast(`Добавлен файл: ${tr.title}`, 'ok');
    } catch (err) {
      toast(err.message, 'err');
    }
  };

  els.playlistCoverInput.onchange = async (e) => {
    const file = e.target.files[0];
    e.target.value = '';
    const plId = state.coverTargetPlaylistId;
    if (!file || !plId) return;
    const fd = new FormData();
    fd.append('file', file);
    try {
      await api(`/api/playlists/${plId}/cover`, { method: 'POST', body: fd });
      await loadPlaylists();
      await renderPlaylistView();
      toast('Обложка обновлена', 'ok');
    } catch (err) {
      toast(err.message, 'err');
    }
  };

  els.customBgInput.onchange = async (e) => {
    const file = e.target.files[0];
    e.target.value = '';
    if (!file) return;
    const fd = new FormData();
    fd.append('file', file);
    try {
      const upd = await api('/api/settings/background', { method: 'POST', body: fd });
      applySettingsPayload(upd);
      if (!els.modalBackdrop.classList.contains('hidden')) {
        openSettingsModal('appearance');
      }
      toast('Фоновое изображение установлено', 'ok');
    } catch (err) {
      toast(err.message, 'err');
    }
  };

  els.globalFilterInput.oninput = () => {
    state.filterQuery = els.globalFilterInput.value;
    els.clearGlobalSearchBtn.classList.toggle('hidden', !state.filterQuery);
    if (state.activeView === 'playlist' || state.activeView === 'liked' || state.activeView === 'all') {
      reloadCurrentView();
    }
  };
  els.clearGlobalSearchBtn.onclick = () => {
    state.filterQuery = '';
    els.globalFilterInput.value = '';
    els.clearGlobalSearchBtn.classList.add('hidden');
    reloadCurrentView();
  };

  els.queueToggleBtn.onclick = () => {
    state.queueDrawerOpen = !state.queueDrawerOpen;
    els.queueDrawer.classList.toggle('hidden', !state.queueDrawerOpen);
    els.queueToggleBtn.classList.toggle('active-accent', state.queueDrawerOpen);
  };
  els.closeQueueBtn.onclick = () => {
    state.queueDrawerOpen = false;
    els.queueDrawer.classList.add('hidden');
    els.queueToggleBtn.classList.remove('active-accent');
  };
  els.clearQueueBtn.onclick = () => {
    if (!state.player.currentTrack) return;
    state.player.queue = [state.player.currentTrack];
    state.player.order = [0];
    state.player.cursor = 0;
    renderQueueDrawer();
    syncNativeIosQueue(false);
  };

  els.playPauseBtn.onclick = togglePlayPause;
  els.nextBtn.onclick = () => playNext(true);
  els.prevBtn.onclick = playPrev;
  els.shuffleBtn.onclick = toggleShuffle;
  els.repeatBtn.onclick = toggleRepeat;
  els.playerLikeBtn.onclick = likeCurrentTrack;
  if (els.playerAddPlBtn) {
    els.playerAddPlBtn.onclick = () => {
      if (state.player.currentTrack) openAddToPlaylistModal(state.player.currentTrack);
    };
  }

  if (els.lyricsToggleBtn) {
    els.lyricsToggleBtn.onclick = () => toggleLyricsMainView();
  }
  if (els.mobileBarLyricsBtn) {
    els.mobileBarLyricsBtn.onclick = () => toggleLyricsMainView();
  }
  if (els.videoBgQuickBtn) {
    els.videoBgQuickBtn.onclick = async () => {
      if (state.prefs.perfMode) {
        return toast('Выключите режим быстродействия для показа видеофона', 'ok');
      }
      const next = state.prefs.videoBgMode === 'off' ? 'always' : 'off';
      state.prefs.videoBgMode = next;
      applyVisualPrefs();
      await saveServerSettings({ video_bg_mode: next });
      if (next === 'off') clearBgVideo();
      else if (state.player.currentTrack) setupTrackVideoBackground(state.player.currentTrack, true);
    };
  }

  const getDurationSec = () => getAudioDuration();

  const applySeekFromSlider = (slider) => {
    const dur = getDurationSec();
    const ratio = Math.max(0, Math.min(1, Number(slider.value) / 1000));
    const targetSec = ratio * dur;
    setSeekUi(targetSec, dur);
    if (dur > 0 && Number.isFinite(targetSec)) {
      setAudioSeekSec(targetSec);
    }
    state.player.seeking = false;
  };

  const bindSeek = (slider) => {
    if (!slider) return;
    slider.onpointerdown = () => { state.player.seeking = true; };
    slider.ontouchstart = () => { state.player.seeking = true; };
    slider.oninput = () => {
      state.player.seeking = true;
      const dur = getDurationSec();
      const ratio = Math.max(0, Math.min(1, Number(slider.value) / 1000));
      setSeekUi(ratio * dur, dur);
    };
    slider.onchange = () => applySeekFromSlider(slider);
    slider.onpointerup = () => {
      if (state.player.seeking) applySeekFromSlider(slider);
    };
    slider.ontouchend = () => {
      if (state.player.seeking) applySeekFromSlider(slider);
    };
    slider.onblur = () => { state.player.seeking = false; };
  };
  bindSeek(els.seekSlider);
  bindSeek(els.mobileSeekSlider);

  const handleVolumeSlider = () => {
    const sliderPct = Math.max(0, Math.min(100, Number(els.volumeSlider.value) || 0));
    const vol = sliderPct / 100;
    state.player.volume = vol;
    if (vol > 0) {
      state.player.lastVolume = vol;
    }
    state.player.muted = vol === 0;
    els.audioPlayer.muted = vol === 0;
    els.audioPlayer.volume = vol;
    localStorage.setItem('amorik_volume', String(vol));
    setVolumeUi(vol, state.player.muted);
  };
  els.volumeSlider.oninput = handleVolumeSlider;
  els.volumeSlider.onchange = handleVolumeSlider;

  els.muteBtn.onclick = () => {
    const isCurrentlySilent = state.player.muted || state.player.volume === 0 || els.audioPlayer.muted;
    if (isCurrentlySilent) {
      const restored = state.player.volume > 0 ? state.player.volume : (state.player.lastVolume || 0.85);
      state.player.volume = restored;
      state.player.muted = false;
      els.audioPlayer.muted = false;
      els.audioPlayer.volume = restored;
      localStorage.setItem('amorik_volume', String(restored));
      setVolumeUi(restored, false);
    } else {
      state.player.lastVolume = state.player.volume > 0 ? state.player.volume : 0.85;
      state.player.muted = true;
      els.audioPlayer.muted = true;
      setVolumeUi(state.player.volume, true);
    }
  };

  els.playerNowTap.onclick = () => {
    if (window.innerWidth <= 768 && state.player.currentTrack) {
      setMobileLyricsVisible(false);
      els.mobilePlayerSheet.classList.remove('hidden');
    }
  };
  els.closeMobileSheetBtn.onclick = () => {
    setMobileLyricsVisible(false);
    els.mobilePlayerSheet.classList.add('hidden');
  };
  if (els.mobileSheetLyricsBtn) {
    els.mobileSheetLyricsBtn.onclick = () => {
      if (els.mobilePlayerSheet) els.mobilePlayerSheet.classList.add('hidden');
      toggleLyricsMainView();
    };
  }
  els.mobileSheetLikeBtn.onclick = likeCurrentTrack;
  if (els.mobileSheetAddPlBtn) {
    els.mobileSheetAddPlBtn.onclick = () => {
      if (state.player.currentTrack) openAddToPlaylistModal(state.player.currentTrack);
    };
  }
  els.mPlayBtn.onclick = togglePlayPause;
  els.mNextBtn.onclick = () => playNext(true);
  els.mPrevBtn.onclick = playPrev;
  els.mShuffleBtn.onclick = toggleShuffle;
  els.mRepeatBtn.onclick = toggleRepeat;

  els.modalBackdrop.onclick = (e) => {
    if (e.target === els.modalBackdrop) closeModal();
  };
  document.addEventListener('click', (e) => {
    if (!els.contextMenu.classList.contains('hidden') && !els.contextMenu.contains(e.target)) {
      closeContextMenu();
    }
  });
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') {
      closeContextMenu();
      closeModal();
    }
    if (e.code === 'Space' && !['INPUT', 'TEXTAREA', 'SELECT', 'BUTTON'].includes(document.activeElement.tagName)) {
      e.preventDefault();
      togglePlayPause();
    }
  });

  document.addEventListener('visibilitychange', () => {
    if (document.hidden) {
      if (els.bgVideo && !els.bgVideo.paused) els.bgVideo.pause();
      pushNativeAndStoreState(true);
    } else if (typeof window.__amorikOnResume === 'function') {
      window.__amorikOnResume();
    }
  });
  window.addEventListener('pagehide', () => {
    flushListenMs(true);
    pushNativeAndStoreState(true);
  });
}

async function boot() {
  initEls();
  applyVisualPrefs();
  initAudioListeners();
  bindEvents();

  try {
    const settings = await api('/api/settings').catch(() => null);
    if (settings) applySettingsPayload(settings);
    await loadPlaylists();
    restorePlayerSnapshot();
    let initialView = 'playlist';
    let initialPlId = state.activePlaylistId;
    try {
      const lastNav = JSON.parse(localStorage.getItem('amorik_last_nav') || 'null');
      const allowedViews = ['playlist', 'playlists', 'albums', 'feed', 'discover', 'import', 'liked', 'all'];
      if (lastNav && allowedViews.includes(lastNav.view)) {
        initialView = lastNav.view;
        if (lastNav.playlistId && state.playlists.some((p) => p.id === lastNav.playlistId)) {
          initialPlId = lastNav.playlistId;
        }
      }
    } catch {}
    await switchView(initialView, initialPlId, false);
    api('/api/native/pending-link')
      .then((res) => {
        if (res && res.link) window.__amorikOnDeepLink(res.link);
      })
      .catch(() => {});
    if (!isIosPlatform()) {
      setTimeout(checkUpdatesOnLaunch, 1200);
    }
  } catch (err) {
    toast(err.message || 'Ошибка инициализации', 'err');
  }
}

document.addEventListener('DOMContentLoaded', boot);
