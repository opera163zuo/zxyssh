import { useMemo, useRef, useState } from 'react';
import { ImagePlus, RotateCcw, Search } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { TERMINAL_COLOR_SCHEMES, getTerminalColorScheme, type TerminalColorScheme } from '../Terminal/terminalThemes';
import { useTerminalPreferencesStore, type TerminalAppearancePreferences } from '../../stores/terminalPreferencesStore';

const CONTROL_CLASS = 'h-9 min-w-0 rounded-md border border-tokyo-bg-hl bg-tokyo-bg px-2.5 text-sm text-tokyo-fg focus:border-tokyo-blue focus:outline-none focus:ring-1 focus:ring-tokyo-blue';

function makePreview(scheme: TerminalColorScheme, fontFamily: string, fontSize: number, fontWeight: number, lineHeight: number, ligatures: boolean) {
  return (
    <div className="overflow-hidden rounded-md border border-tokyo-bg-hl" style={{ backgroundColor: scheme.background, color: scheme.foreground }}>
      <div className="flex items-center gap-1 border-b border-current/15 px-2 py-1 text-[10px] opacity-70">
        <span className="h-1.5 w-1.5 rounded-full" style={{ background: scheme.green }} />
        <span>terminal preview</span>
      </div>
      <pre className="overflow-x-auto p-3 text-xs" style={{ fontFamily, fontSize: `${Math.min(fontSize, 15)}px`, fontWeight, lineHeight, fontVariantLigatures: ligatures ? 'normal' : 'none' }}>
        <span style={{ color: scheme.green }}>user@host</span>:<span style={{ color: scheme.blue }}>~/project</span>$ ls{ '\n' }
        <span style={{ color: scheme.blue }}>src/</span>  <span style={{ color: scheme.cyan }}>README.md</span>  <span style={{ color: scheme.red }}>deploy.sh</span>{ '\n' }
        <span style={{ color: scheme.yellow }}>const</span> ready = a != b &amp;&amp; c =&gt; true
      </pre>
    </div>
  );
}

export function TerminalAppearanceSettings() {
  const { t } = useTranslation();
  const appearance = useTerminalPreferencesStore((state) => state.appearance);
  const updateAppearance = useTerminalPreferencesStore((state) => state.updateAppearance);
  const resetAppearance = useTerminalPreferencesStore((state) => state.resetAppearance);
  const [themeQuery, setThemeQuery] = useState('');
  const [error, setError] = useState<string | null>(null);
  const imageInputRef = useRef<HTMLInputElement>(null);

  const visibleSchemes = useMemo(() => {
    const query = themeQuery.trim().toLocaleLowerCase();
    return TERMINAL_COLOR_SCHEMES.filter((scheme) => !query || scheme.name.toLocaleLowerCase().includes(query));
  }, [themeQuery]);
  const selectedScheme = getTerminalColorScheme(appearance.themeId);

  const update = <K extends keyof TerminalAppearancePreferences>(key: K, value: TerminalAppearancePreferences[K]) => {
    updateAppearance({ [key]: value } as Pick<TerminalAppearancePreferences, K>);
  };

  const chooseBackground = async (file: File | undefined) => {
    setError(null);
    if (!file) return;
    if (!['image/png', 'image/jpeg', 'image/gif', 'image/webp', 'image/bmp'].includes(file.type.toLowerCase())) {
      setError(t('settings.appearanceInvalidImage'));
      return;
    }
    if (file.size > 64 * 1024 * 1024) {
      setError(t('settings.appearanceImageTooLarge'));
      return;
    }
    try {
      const bitmap = await createImageBitmap(file);
      const withinPixelLimit = bitmap.width * bitmap.height <= 100_000_000;
      bitmap.close();
      if (!withinPixelLimit) {
        setError(t('settings.appearanceImageTooLarge'));
        return;
      }
    } catch {
      setError(t('settings.appearanceInvalidImage'));
      return;
    }
    // Read the selected image bytes without exposing arbitrary local paths to
    // the webview, then persist the resulting data URL in IndexedDB.
    const reader = new FileReader();
    reader.onload = () => {
      if (typeof reader.result === 'string') update('backgroundDataUrl', reader.result);
      else setError(t('settings.appearanceImageReadFailed'));
    };
    reader.onerror = () => setError(t('settings.appearanceImageReadFailed'));
    reader.readAsDataURL(file);
  };

  return (
    <div data-testid="terminal-appearance-settings" className="space-y-4 border-b border-tokyo-bg-hl pb-5">
      <div className="flex items-center justify-between gap-3">
        <div>
          <h3 className="text-sm font-semibold text-tokyo-fg">{t('settings.terminalAppearance')}</h3>
          <p className="mt-0.5 text-xs text-tokyo-comment">{t('settings.terminalAppearanceDesc')}</p>
        </div>
        <button type="button" className="inline-flex h-8 shrink-0 items-center gap-1.5 rounded-md border border-tokyo-bg-hl px-2.5 text-xs text-tokyo-fg hover:bg-tokyo-bg-hl focus:outline-none focus:ring-2 focus:ring-tokyo-blue" onClick={resetAppearance}>
          <RotateCcw className="h-3.5 w-3.5" />{t('settings.appearanceReset')}
        </button>
      </div>

      <div className="grid gap-3 sm:grid-cols-2">
        <label className="space-y-1.5 text-xs text-tokyo-comment">
          <span>{t('settings.fontFamily')}</span>
          <input className={`${CONTROL_CLASS} w-full font-mono`} list="terminal-monospace-fonts" value={appearance.fontFamily} onChange={(event) => update('fontFamily', event.target.value)} aria-label={t('settings.fontFamily')} />
          <datalist id="terminal-monospace-fonts">
            {['JetBrains Mono', 'Cascadia Mono', 'Cascadia Code', 'Fira Code', 'Iosevka', 'Hack', 'DejaVu Sans Mono', 'Menlo', 'Monaco', 'Consolas', 'monospace'].map((font) => <option key={font} value={font} />)}
          </datalist>
        </label>
        <label className="space-y-1.5 text-xs text-tokyo-comment">
          <span>{t('settings.fontSize')} · {appearance.fontSize}px</span>
          <input className="h-9 w-full accent-tokyo-blue" type="range" min="8" max="32" step="0.5" value={appearance.fontSize} onChange={(event) => update('fontSize', Number(event.target.value))} aria-label={t('settings.fontSize')} />
        </label>
        <label className="space-y-1.5 text-xs text-tokyo-comment">
          <span>{t('settings.lineHeight')} · {appearance.lineHeight.toFixed(2)}×</span>
          <input className="h-9 w-full accent-tokyo-blue" type="range" min="0.8" max="2" step="0.05" value={appearance.lineHeight} onChange={(event) => update('lineHeight', Number(event.target.value))} aria-label={t('settings.lineHeight')} />
        </label>
        <label className="space-y-1.5 text-xs text-tokyo-comment">
          <span>{t('settings.fontWeight')}</span>
          <select className={`${CONTROL_CLASS} w-full`} value={appearance.fontWeight} onChange={(event) => update('fontWeight', Number(event.target.value))} aria-label={t('settings.fontWeight')}>
            {[300, 400, 500, 600, 700].map((weight) => <option key={weight} value={weight}>{t(`settings.fontWeight${weight}`)}</option>)}
          </select>
        </label>
      </div>

      <label className="flex min-h-10 items-center gap-2 text-sm text-tokyo-fg">
        <input type="checkbox" className="h-4 w-4 accent-tokyo-blue" checked={appearance.ligatures} onChange={(event) => update('ligatures', event.target.checked)} />
        <span>{t('settings.fontLigatures')}</span>
      </label>

      <div className="space-y-2">
        <div className="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
          <div>
            <h4 className="text-sm font-medium text-tokyo-fg">{t('settings.colorScheme')}</h4>
            <p className="text-xs text-tokyo-comment">{t('settings.colorSchemeDesc')}</p>
          </div>
          <div className="relative w-full sm:w-56">
            <Search className="pointer-events-none absolute left-2.5 top-2.5 h-4 w-4 text-tokyo-comment" />
            <input className={`${CONTROL_CLASS} w-full pl-8`} value={themeQuery} onChange={(event) => setThemeQuery(event.target.value)} placeholder={t('settings.searchColorSchemes')} aria-label={t('settings.searchColorSchemes')} />
          </div>
        </div>
        <div className="grid max-h-52 grid-cols-1 gap-2 overflow-y-auto rounded-md border border-tokyo-bg-hl bg-tokyo-bg-dark p-2 sm:grid-cols-2" role="radiogroup" aria-label={t('settings.colorScheme')}>
          {visibleSchemes.map((scheme) => {
            const selected = scheme.id === appearance.themeId;
            return (
              <button key={scheme.id} type="button" role="radio" aria-checked={selected} onClick={() => update('themeId', scheme.id)} className={`flex min-w-0 items-center gap-2 rounded-md border p-2 text-left focus:outline-none focus:ring-2 focus:ring-tokyo-blue ${selected ? 'border-tokyo-blue bg-tokyo-selection' : 'border-transparent hover:border-tokyo-bg-hl hover:bg-tokyo-bg'}`}>
                <span className="flex h-8 w-8 shrink-0 items-center justify-center rounded border border-white/10 font-mono text-sm font-bold" style={{ color: scheme.foreground, backgroundColor: scheme.previewBackground }}>Aa</span>
                <span className="min-w-0 flex-1 truncate text-xs font-medium text-tokyo-fg">{scheme.name}</span>
                <span className="flex shrink-0 gap-0.5" aria-hidden="true">{[scheme.red, scheme.green, scheme.yellow, scheme.blue, scheme.magenta].map((color) => <i key={color} className="h-2 w-2 rounded-full" style={{ backgroundColor: color }} />)}</span>
              </button>
            );
          })}
          {visibleSchemes.length === 0 && <p className="col-span-full py-4 text-center text-xs text-tokyo-comment">{t('settings.noColorSchemes')}</p>}
        </div>
        {makePreview(selectedScheme, appearance.fontFamily, appearance.fontSize, appearance.fontWeight, appearance.lineHeight, appearance.ligatures)}
      </div>

      <div className="grid gap-3 sm:grid-cols-[minmax(0,1fr)_10rem] sm:items-end">
        <div className="min-w-0">
          <h4 className="text-sm font-medium text-tokyo-fg">{t('settings.terminalBackground')}</h4>
          <p className="text-xs text-tokyo-comment">{t('settings.terminalBackgroundDesc')}</p>
          <div className="mt-2 flex flex-wrap items-center gap-2">
            <input ref={imageInputRef} className="sr-only" type="file" accept="image/png,image/jpeg,image/gif,image/webp,image/bmp" onChange={(event) => { void chooseBackground(event.target.files?.[0]); event.currentTarget.value = ''; }} />
            <button type="button" className="inline-flex h-9 items-center gap-2 rounded-md border border-tokyo-bg-hl px-3 text-sm text-tokyo-fg hover:bg-tokyo-bg-hl focus:outline-none focus:ring-2 focus:ring-tokyo-blue" onClick={() => imageInputRef.current?.click()}><ImagePlus className="h-4 w-4" />{t('settings.chooseImage')}</button>
            {appearance.backgroundDataUrl && <button type="button" className="h-9 rounded-md px-2.5 text-sm text-tokyo-red hover:bg-tokyo-red/10 focus:outline-none focus:ring-2 focus:ring-tokyo-blue" onClick={() => update('backgroundDataUrl', null)}>{t('settings.removeImage')}</button>}
          </div>
          {error && <p role="alert" className="mt-2 text-xs text-tokyo-red">{error}</p>}
          {appearance.backgroundDataUrl && <div className="mt-2 h-14 overflow-hidden rounded-md border border-tokyo-bg-hl" style={{ backgroundImage: `url(${appearance.backgroundDataUrl})`, backgroundSize: appearance.backgroundFit === 'tile' ? 'auto' : appearance.backgroundFit === 'contain' ? 'contain' : 'cover', backgroundRepeat: appearance.backgroundFit === 'tile' ? 'repeat' : 'no-repeat', backgroundPosition: 'center' }} />}
          {appearance.backgroundDataUrl && (
            <label className="mt-2 block space-y-1.5 text-xs text-tokyo-comment">
              <span>{t('settings.backgroundFit')}</span>
              <select className={`${CONTROL_CLASS} w-full`} value={appearance.backgroundFit} onChange={(event) => update('backgroundFit', event.target.value as TerminalAppearancePreferences['backgroundFit'])} aria-label={t('settings.backgroundFit')}>
                <option value="cover">{t('settings.backgroundCover')}</option>
                <option value="contain">{t('settings.backgroundContain')}</option>
                <option value="tile">{t('settings.backgroundTile')}</option>
              </select>
            </label>
          )}
        </div>
        <label className="space-y-1.5 text-xs text-tokyo-comment">
          <span>{t('settings.backgroundOpacity')} · {appearance.backgroundOpacity}%</span>
          <input className="h-9 w-full accent-tokyo-blue" type="range" min="5" max="100" step="5" value={appearance.backgroundOpacity} disabled={!appearance.backgroundDataUrl} onChange={(event) => update('backgroundOpacity', Number(event.target.value))} aria-label={t('settings.backgroundOpacity')} />
        </label>
      </div>
    </div>
  );
}
