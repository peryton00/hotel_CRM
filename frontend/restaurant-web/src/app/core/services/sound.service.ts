import { Injectable, signal } from '@angular/core';

// Compact, pre-rendered 8kHz 8-bit PCM WAV restaurant chime (3 notes: G5 -> B5 -> D6)
// Zero AudioContext allocations, zero Web Audio thread lockups, zero external dependencies
const CHIME_WAV_BASE64 =
  'data:audio/wav;base64,UklGRuQIAABXQVZFZm10IBAAAAABAAEAQB8AAEAfAAABAAgAZGF0YcAIAAB/mamqm4JoV1RhepSmqp6HbVpUXnSOoqqhjHJdVVxwiZ+po5F4YlZaa4Sap6WVfWZYWWd+lqWmmIJrW1hkepGippyHb15YYXWMn6Wei3RhWV9xh5ukoI95ZVpdbYOXo6GTfmlcXGl+k6GiloJtXlxmeo+eopmGcWFcZHWLm6Kbi3ZkXWJyhpihnY56aF5gboKVn56SfmtgX2t+kZ2flIJvYl9oeo2bn5eGc2RfZnaJmJ6ZindnYGRzhZWdmo17amFjb4GSnJuQf21jYm1+j5qck4JxZWJqeouYnJWGdGdiaHeIlpuWiXhqY2dzhJOamIx8bGRmcYGQmZmPf29mZW59jZiZkYJzZ2VseoqWmZOFdmllaneHk5mUiHlsZml0g5GYlot8bmdocoCOl5aNf3FoaHB9i5WXj4J0amdueomTl5GFd2xobHiGkZaSiHpuaGt1g4+Vk4p9cGlqc4CNlJSMgHNqanF9ipOUjoJ1bGpveoeRlJCFeG5qbniFj5SRh3twa212go2Tkol9cmtsdICLkpKLgHRtbHJ9iZGSjYJ2bmxxe4aPko6EeXBsb3iEjpKPh3txbW52goyRkIh+c21udX+KkJCKgHVubnN9iI+QjIJ4cG5ye4WOkI2EenFucXmDjJCOhnxzbnB3gYqPjoh+dW9vdX+Ijo+JgHZwb3R9h42PioJ4cW9ze4WMj4yEenNvcnmDi46Mhnx0cHF4gYmOjYd+dnFxdn+HjY2IgHdycXWcsqyPbFZYb42gnYlwYmh9lJ6Ue2JYZYOhrqGBXUpTdJu0sZRtUExjh6StnH5jWmaAlpyQemhldIucm4htW11zkqmqk3BUTmGFpbKkg2FQWHSTpqKMcWBjdYyYlINvZm2Clp2SemJaZoGeq6GEZFFWcZOqqpR0W1Zng5uilX5qZG6Ck5WJdmhpeI2cmYduXF5yj6WnlHZbVGOAnamfhWpbYHWOnJmIdGhreoyUjn5tZ3CElpyRe2RbZn+Zpp+HalhbcIyho5J5ZF9sgZOZj31ua3WFkZGFdGhreo6bmYdwX19xi5+jlHpjWmV9laCahnBkZ3eKlZKEdG1xf42Si3tsaHGElpuRfGdeZnyUoZyJcGBgcIeZnI97a2dxgY+SiXtwb3mHkY+Dc2lreo2amIhzY2Fwhpmfk35pYWh7j5mUhXRrbnqIkIyAdG91go6RiXpsaXKDlJqRf2tiaHqPm5mJdWdmcoSSlYx8cG11goyNhXlxcnyJkY6Cc2lseouXl4l2Z2Vwg5SZkYBvZ2x7ipKMfXBrcoCNk41/cWtxfoySjoFzbHB9i5KOgnRsb3uJkY+DdW1veoiRj4V3bm55h5CQhnhubniFj5CHem9udoSOkIh7cG51go2QiXxxbnWBjJCKfnJudICLkIt/c25zfoqQi4B0b3J9iY+MgXVvcnyIj4yDd3Bxe4eOjYR4cHF6ho6NhXlxcXmEjY2GenJxeIOMjYd7cnB3gouOh31zcXaBirGzjl1FV4extZJiSVmEqKyOaFZlh5+bgWdjeJKbi29faoiioINgU2iRrqmDWUpjkbGth1xMYoyrqIdjVmmLoJp/Z2R4kZmKcWRviZ2ZfmFbcZWqnnpYUm6YsKR9WFBrlKyigF5Xbo+imH1lZXmRmIlyZ3GJmZN7ZGJ4lqSVdFlad5yrmnRWVnSaq5t4W1p0lKKVeWNle5KXiHNpc4iVj3poaHyVno5wXGJ/naaRbldefZ6olHFaXnuZopF0Ymd+k5eHcmpzh5ONemttf5OYiG9haoWdn4lqWmWEoKOMbFpkgZygjHBhaYGVl4ZxanSHkox7bXCAkZOEb2ZwiJuYgmhebYqfnYRoXGuInpyGa2FthZeWg29pdYiRi3tvcYCPkIJwanWKl5J9aGN0jp6XfmVgcY2emIBoYnGKmZSAbWp3iZKLe3BygI2NgXJueIqUjXppaXqQmpB5ZWR4kZyTe2Zldo2ZkXxranmLkop6cHOAjIyAc3F6iZCJeGxufpCWinVman2Tmo12Zmh7kZiNeGtxgpGRg3JrdIaSj4BwbHeJko18bm17i5KKeW1vfo2Rh3ZscoGPkIR0bXSEkI6AcW13h5GMfXBueoqRinpvcH2MkId3bnKAjo+EdW50g4+OgXNud4aPjH5xb3qIkIp7cHB8io+HeW9yf4yPhXZvdIKNjYJ0b3eFjox/cnB5h4+KfHFxfImOh3pwc3+LjoV3cHSBjI2CdXB3hI2LgHRxeYaNiX1ycnuIjYd7cnN+io2FeXF1gIuMg3dxd4OMi4B1cnmFjIl+dHJ7h4yHfHNzfYmMhXpydYCKi4N4cneCi4qBdnJ5hIuJf3Vze4aMh3x0dH2Hi4V6c3V/iYuDeXN3gYqKgXdzeYOKiX92dHqFi4d9dXR8houFe3R2foiKhHp0d4CJiYJ4dHmCiYiAd3R6hIqHfnZ1fIaKhXx1dn6HiYR6dXeAiImCeXV5gomIgHh1eoOJh353dXyFiYV9dnZ+homEe3V3f4eIgnp1eYGIiIF4dXqDiId/d3Z8hIiFfXd3fYWIhHx2eH+GiIJ6dnmAh4eBeXZ6goeGf3h2e4OIhX53d32EiIR8d3h+hYeDe3d5gIaHgXp3eoGHhoB5d3uDh4V+eHd9hIeEfXh4foWHg3x3eYCGhoF6d3qBhoaAend7goaFf3l4fYOHhH14eH6EhoN8eHl/hYaCe3h6gIaFgHp4e4KGhX95eHyDhoR+eXl+hIaDfXh5f4SGgnx4eoCFhYF7eHuBhYV/enl8goaEfnl5fYOGg315en6EhYJ8eXqAhIWBe3l7gYWEgHp5fIKFhH96eX2DhYN+eXp+g4WCfXl6f4SFgXx5e4CEhIB7eXyBhYR/enp9goWDfnp6foOFgn16e3+DhIF8enuAhISAe3p8gYSDf3t6fYKEg356en6ChIJ9ent/g4SBfXp7gIOEgHx6fICEg397en2BhIN/e3p+goSCfnp7f4OEgX16e3+Dgw==';

export interface SoundPreset {
  id: string;
  label: string;
  subtitle: string;
  notes?: { freq: number; ms: number }[];
}

export const DEFAULT_SOUND_ID = 'default-notification';
const DEFAULT_SOUND_PATH = '/sounds/default-notification.mp3';

export const SOUND_PRESETS: SoundPreset[] = [
  {
    id: DEFAULT_SOUND_ID,
    label: 'Default Notification',
    subtitle: 'Signature POS order chime',
  },
  { id: 'classic-chime', label: 'Classic Chime', subtitle: 'G5 · B5 · D6 triad' },
  {
    id: 'service-bell',
    label: 'Service Bell',
    subtitle: 'Crisp single counter ding',
    notes: [{ freq: 1046.5, ms: 260 }],
  },
  {
    id: 'double-bell',
    label: 'Double Bell',
    subtitle: 'Quick two-tap bell',
    notes: [
      { freq: 1318.5, ms: 110 },
      { freq: 0, ms: 55 },
      { freq: 1318.5, ms: 180 },
    ],
  },
  {
    id: 'warm-marimba',
    label: 'Warm Marimba',
    subtitle: 'C5 · E5 · G5 soft rise',
    notes: [
      { freq: 523.25, ms: 110 },
      { freq: 659.25, ms: 110 },
      { freq: 783.99, ms: 190 },
    ],
  },
  {
    id: 'kitchen-alert',
    label: 'Kitchen Alert',
    subtitle: 'Urgent 4-note dispatch',
    notes: [
      { freq: 880, ms: 90 },
      { freq: 659.25, ms: 90 },
      { freq: 880, ms: 90 },
      { freq: 1174.66, ms: 180 },
    ],
  },
  {
    id: 'soft-zen',
    label: 'Soft Zen',
    subtitle: 'Gentle D5 · A5 tone',
    notes: [
      { freq: 587.33, ms: 150 },
      { freq: 880, ms: 240 },
    ],
  },
  {
    id: 'cash-register',
    label: 'Cash Register',
    subtitle: 'Bright B5 · D6 · G6',
    notes: [
      { freq: 987.77, ms: 85 },
      { freq: 1174.66, ms: 85 },
      { freq: 1567.98, ms: 200 },
    ],
  },
  {
    id: 'royal-gong',
    label: 'Deep Gong',
    subtitle: 'Low C4 · G4 resonance',
    notes: [
      { freq: 261.63, ms: 190 },
      { freq: 392.0, ms: 280 },
    ],
  },
];

const SOUND_ID_KEY = 'hotel_crm_sound_id';
const SOUND_VOLUME_KEY = 'hotel_crm_sound_volume';
const CUSTOM_SOUND_DATA_KEY = 'hotel_crm_sound_custom_data';
const CUSTOM_SOUND_NAME_KEY = 'hotel_crm_sound_custom_name';

function buildWavDataUri(notes: { freq: number; ms: number }[]): string {
  const sampleRate = 8000;
  const totalSamples = notes.reduce(
    (sum, n) => sum + Math.max(1, Math.round((sampleRate * n.ms) / 1000)),
    0,
  );
  const bytes = new Uint8Array(44 + totalSamples);
  const writeStr = (offset: number, s: string) => {
    for (let i = 0; i < s.length; i++) bytes[offset + i] = s.charCodeAt(i);
  };
  const writeU32 = (offset: number, v: number) => {
    bytes[offset] = v & 0xff;
    bytes[offset + 1] = (v >> 8) & 0xff;
    bytes[offset + 2] = (v >> 16) & 0xff;
    bytes[offset + 3] = (v >> 24) & 0xff;
  };
  writeStr(0, 'RIFF');
  writeU32(4, 36 + totalSamples);
  writeStr(8, 'WAVEfmt ');
  writeU32(16, 16);
  bytes[20] = 1;
  bytes[22] = 1;
  writeU32(24, sampleRate);
  writeU32(28, sampleRate);
  bytes[32] = 1;
  bytes[34] = 8;
  writeStr(36, 'data');
  writeU32(40, totalSamples);

  let pos = 44;
  for (const n of notes) {
    const count = Math.max(1, Math.round((sampleRate * n.ms) / 1000));
    for (let i = 0; i < count; i++) {
      const env = Math.min(1, i / 40) * Math.max(0, 1 - i / count);
      const sample = n.freq > 0 ? Math.sin((2 * Math.PI * n.freq * i) / sampleRate) * env * 0.7 : 0;
      bytes[pos++] = Math.max(0, Math.min(255, Math.round(128 + sample * 127)));
    }
  }

  let bin = '';
  for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
  return `data:audio/wav;base64,${btoa(bin)}`;
}

@Injectable({
  providedIn: 'root',
})
export class SoundService {
  readonly presets = SOUND_PRESETS;
  readonly isMuted = signal<boolean>(this.loadMutedPreference());
  readonly selectedSoundId = signal<string>(this.loadSelectedSoundId());
  readonly volume = signal<number>(this.loadVolume());
  readonly customSoundName = signal<string>(this.loadCustomName());
  readonly hasCustomSound = signal<boolean>(Boolean(this.loadCustomData()));

  private audioEl: HTMLAudioElement | null = null;
  private activeSrc = '';
  private lastPlayedTime = 0;
  private readonly encodedCache = new Map<string, string>();

  constructor() {
    this.syncAudioElement();
  }

  private resolveAudioSrc(id: string): string {
    if (id === 'custom') {
      const custom = this.loadCustomData();
      if (custom) return custom;
    }
    if (id === DEFAULT_SOUND_ID) return DEFAULT_SOUND_PATH;
    if (id === 'classic-chime') return CHIME_WAV_BASE64;
    const cached = this.encodedCache.get(id);
    if (cached) return cached;
    const preset = SOUND_PRESETS.find((p) => p.id === id);
    if (preset?.notes) {
      const uri = buildWavDataUri(preset.notes);
      this.encodedCache.set(id, uri);
      return uri;
    }
    return DEFAULT_SOUND_PATH;
  }

  private syncAudioElement(id = this.selectedSoundId()): void {
    if (typeof window === 'undefined' || typeof Audio === 'undefined') return;
    const src = this.resolveAudioSrc(id);
    try {
      if (!this.audioEl || this.activeSrc !== src) {
        this.audioEl = new Audio(src);
        this.audioEl.preload = 'auto';
        this.activeSrc = src;
      }
      this.audioEl.volume = this.volume();
    } catch {
      // Fallback for restricted environments
    }
  }

  selectSound(id: string): void {
    const valid = id === 'custom' ? this.hasCustomSound() : SOUND_PRESETS.some((p) => p.id === id);
    const next = valid ? id : DEFAULT_SOUND_ID;
    this.selectedSoundId.set(next);
    if (typeof localStorage !== 'undefined') {
      try {
        localStorage.setItem(SOUND_ID_KEY, next);
      } catch {}
    }
    this.syncAudioElement(next);
  }

  setVolume(value: number): void {
    const clamped = Math.max(0, Math.min(1, Number(value) || 0));
    this.volume.set(clamped);
    if (typeof localStorage !== 'undefined') {
      try {
        localStorage.setItem(SOUND_VOLUME_KEY, String(clamped));
      } catch {}
    }
    if (this.audioEl) {
      this.audioEl.volume = clamped;
    }
  }

  setCustomSound(name: string, dataUrl: string): boolean {
    if (!dataUrl.startsWith('data:audio/') || dataUrl.length > 1_200_000) {
      return false;
    }
    const cleanName = name.trim() || 'Custom Sound';
    if (typeof localStorage !== 'undefined') {
      try {
        localStorage.setItem(CUSTOM_SOUND_DATA_KEY, dataUrl);
        localStorage.setItem(CUSTOM_SOUND_NAME_KEY, cleanName);
      } catch {
        return false;
      }
    }
    this.customSoundName.set(cleanName);
    this.hasCustomSound.set(true);
    this.selectSound('custom');
    return true;
  }

  clearCustomSound(): void {
    if (typeof localStorage !== 'undefined') {
      try {
        localStorage.removeItem(CUSTOM_SOUND_DATA_KEY);
        localStorage.removeItem(CUSTOM_SOUND_NAME_KEY);
      } catch {}
    }
    this.customSoundName.set('');
    this.hasCustomSound.set(false);
    if (this.selectedSoundId() === 'custom') {
      this.selectSound(DEFAULT_SOUND_ID);
    }
  }

  toggleMute(): boolean {
    const next = !this.isMuted();
    this.isMuted.set(next);
    if (typeof localStorage !== 'undefined') {
      try {
        localStorage.setItem('hotel_crm_sound_muted', next ? 'true' : 'false');
      } catch {}
    }
    if (!next) {
      this.playOrderArrivalSound();
    }
    return next;
  }

  setMuted(muted: boolean): void {
    this.isMuted.set(muted);
    if (typeof localStorage !== 'undefined') {
      try {
        localStorage.setItem('hotel_crm_sound_muted', muted ? 'true' : 'false');
      } catch {}
    }
  }

  playPreview(id = this.selectedSoundId()): void {
    if (typeof window === 'undefined') return;
    this.playAudio(id);
  }

  playOrderArrivalSound(): void {
    if (this.isMuted()) return;
    if (typeof window === 'undefined') return;

    // 1-second debounce prevents overlapping bursts
    const now = Date.now();
    if (now - this.lastPlayedTime < 1000) return;
    this.lastPlayedTime = now;

    this.playAudio(this.selectedSoundId());
  }

  private playAudio(id: string): void {
    try {
      this.syncAudioElement(id);
      if (this.audioEl) {
        this.audioEl.currentTime = 0;
        const playPromise = this.audioEl.play();
        if (playPromise !== undefined) {
          playPromise.catch(() => {
            // Safe ignore if browser blocks autoplay before first user interaction
          });
        }
      }
    } catch {
      // Audio fallback - never throw or block UI thread
    }
  }

  private loadMutedPreference(): boolean {
    if (typeof localStorage === 'undefined') return false;
    try {
      return localStorage.getItem('hotel_crm_sound_muted') === 'true';
    } catch {
      return false;
    }
  }

  private loadSelectedSoundId(): string {
    if (typeof localStorage === 'undefined') return DEFAULT_SOUND_ID;
    try {
      return localStorage.getItem(SOUND_ID_KEY) || DEFAULT_SOUND_ID;
    } catch {
      return DEFAULT_SOUND_ID;
    }
  }

  private loadVolume(): number {
    if (typeof localStorage === 'undefined') return 0.45;
    try {
      const raw = Number(localStorage.getItem(SOUND_VOLUME_KEY));
      return Number.isFinite(raw) && raw >= 0 && raw <= 1 ? raw : 0.45;
    } catch {
      return 0.45;
    }
  }

  private loadCustomData(): string {
    if (typeof localStorage === 'undefined') return '';
    try {
      return localStorage.getItem(CUSTOM_SOUND_DATA_KEY) || '';
    } catch {
      return '';
    }
  }

  private loadCustomName(): string {
    if (typeof localStorage === 'undefined') return '';
    try {
      return localStorage.getItem(CUSTOM_SOUND_NAME_KEY) || '';
    } catch {
      return '';
    }
  }
}
