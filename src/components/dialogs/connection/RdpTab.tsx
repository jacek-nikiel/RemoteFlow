import React from 'react';
import { clampTyped, MAX_RDP_SIZE, MIN_RDP_SIZE } from '../../../utils/numberInput';
import { useT } from '../../../i18n';
import type { ConnectionForm } from './useConnectionForm';

/** RDP settings tab: resolution, domain, clipboard, sound. */
export const RdpTab: React.FC<{ f: ConnectionForm }> = ({ f }) => {
  const t = useT();
  const { rdpWidth, setRdpWidth, rdpHeight, setRdpHeight, rdpSound, setRdpSound, rdpClipboard, setRdpClipboard, rdpLegacyGraphics, setRdpLegacyGraphics } = f;
  return (
      <div className="space-y-4">
        <div className="grid grid-cols-2 gap-4">
          <div>
            <label className="block text-xs font-semibold text-slate-300">
              {t('Szerokość (px)')}
            </label>
            <input
              type="number"
              min={MIN_RDP_SIZE}
              max={MAX_RDP_SIZE}
              step={1}
              value={rdpWidth || ''}
              onChange={(e) => setRdpWidth(clampTyped(e.target.value, MAX_RDP_SIZE))}
              className="mt-1.5 w-full rounded-lg border border-slate-700 bg-slate-800/80 px-3 py-2 text-xs text-white focus:border-cyan-500 focus:outline-none"
            />
          </div>
          <div>
            <label className="block text-xs font-semibold text-slate-300">
              {t('Wysokość (px)')}
            </label>
            <input
              type="number"
              min={MIN_RDP_SIZE}
              max={MAX_RDP_SIZE}
              step={1}
              value={rdpHeight || ''}
              onChange={(e) => setRdpHeight(clampTyped(e.target.value, MAX_RDP_SIZE))}
              className="mt-1.5 w-full rounded-lg border border-slate-700 bg-slate-800/80 px-3 py-2 text-xs text-white focus:border-cyan-500 focus:outline-none"
            />
          </div>
        </div>

        <div className="space-y-2 pt-2">
          <label className="flex items-center gap-2 cursor-pointer">
            <input
              type="checkbox"
              checked={rdpClipboard}
              onChange={(e) => setRdpClipboard(e.target.checked)}
              className="h-4 w-4 rounded border-slate-700 bg-slate-800 text-cyan-500 focus:ring-0"
            />
            <span className="text-xs text-slate-300">
              {t('Synchronizacja schowka (kopiuj / wklej)')}
            </span>
          </label>

          <label className="flex items-center gap-2 cursor-pointer">
            <input
              type="checkbox"
              checked={rdpSound}
              onChange={(e) => setRdpSound(e.target.checked)}
              className="h-4 w-4 rounded border-slate-700 bg-slate-800 text-cyan-500 focus:ring-0"
            />
            <span className="text-xs text-slate-300">
              {t('Przesyłanie dźwięku z pulpitu zdalnego')}
            </span>
          </label>

          <label className="flex items-start gap-2 cursor-pointer">
            <input
              type="checkbox"
              checked={rdpLegacyGraphics}
              onChange={(e) => setRdpLegacyGraphics(e.target.checked)}
              className="mt-0.5 h-4 w-4 rounded border-slate-700 bg-slate-800 text-cyan-500 focus:ring-0"
            />
            <span className="text-xs text-slate-300">
              {t('Klasyczna grafika (bez potoku GFX)')}
              <span className="block text-[10px] text-slate-500">
                {t('Wbudowany klient: dla serwerów, przy których obraz się nie pojawia albo połączenie wisi przy logowaniu. Wolniejsze przy dużych zmianach ekranu.')}
              </span>
            </span>
          </label>
        </div>
      </div>
  );
};
