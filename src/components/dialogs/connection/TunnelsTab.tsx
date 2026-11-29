import React from 'react';
import { ArrowRightLeft, Plus, Trash2 } from 'lucide-react';
import { clampTyped, MAX_PORT } from '../../../utils/numberInput';
import { useT } from '../../../i18n';
import type { ConnectionForm } from './useConnectionForm';

/** SSH tunnels tab (port forwarding rules). */
export const TunnelsTab: React.FC<{ f: ConnectionForm }> = ({ f }) => {
  const t = useT();
  const { portForwarding, addPortForwardRule, removePortForwardRule, updatePortForwardRule } = f;
  return (
      <div className="space-y-4">
        <div className="rounded-xl border border-slate-800 bg-slate-950/60 p-4 space-y-3">
          <div>
            <h3 className="text-xs font-bold text-white uppercase tracking-wider flex items-center gap-2">
              <ArrowRightLeft className="h-4 w-4 text-cyan-400" />
              {t('Przekierowania Portów (Port Forwarding)')}
            </h3>
            <p className="mt-1 text-xs text-slate-400 leading-relaxed">
              {t('Konfiguracja tuneli SSH: ruch lokalny do zdalnego (Local -L), ruch zdalny do lokalnego (Remote -R) oraz dynamiczny serwer proxy (Dynamic SOCKS5 -D).')}
            </p>
          </div>

          {/* Ergonomic button bar below description */}
          <div className="flex flex-wrap items-center gap-2 pt-2 border-t border-slate-800/80">
            <button
              type="button"
              onClick={() => addPortForwardRule('local')}
              className="inline-flex items-center gap-1.5 rounded-lg border border-slate-700 bg-slate-800/90 px-3 py-1.5 text-xs font-medium text-slate-200 hover:border-cyan-500/50 hover:bg-slate-700 hover:text-white transition-all shadow-xs cursor-pointer"
            >
              <Plus className="h-3.5 w-3.5 text-emerald-400" />
              {t('Dodaj Local (-L)')}
            </button>
            <button
              type="button"
              onClick={() => addPortForwardRule('remote')}
              className="inline-flex items-center gap-1.5 rounded-lg border border-slate-700 bg-slate-800/90 px-3 py-1.5 text-xs font-medium text-slate-200 hover:border-cyan-500/50 hover:bg-slate-700 hover:text-white transition-all shadow-xs cursor-pointer"
            >
              <Plus className="h-3.5 w-3.5 text-amber-400" />
              {t('Dodaj Remote (-R)')}
            </button>
            <button
              type="button"
              onClick={() => addPortForwardRule('dynamic')}
              className="inline-flex items-center gap-1.5 rounded-lg border border-cyan-500/40 bg-cyan-600/20 px-3 py-1.5 text-xs font-medium text-cyan-300 hover:bg-cyan-600/30 hover:border-cyan-400 transition-all shadow-xs cursor-pointer"
            >
              <Plus className="h-3.5 w-3.5 text-cyan-400" />
              {t('Dodaj Dynamic SOCKS5 (-D)')}
            </button>
          </div>
        </div>

        {portForwarding.length === 0 ? (
          <div className="rounded-xl border border-dashed border-slate-800 p-8 text-center text-xs text-slate-500">
            {t('Brak skonfigurowanych przekierowań portów. Kliknij przycisk powyżej, aby dodać tunel.')}
          </div>
        ) : (
          <div className="space-y-2">
            {portForwarding.map((rule) => (
              <div
                key={rule.id}
                className="flex items-center gap-3 rounded-xl border border-slate-800 bg-slate-950/60 p-3"
              >
                {/* Enabled switch */}
                <input
                  type="checkbox"
                  checked={rule.enabled}
                  onChange={(e) => updatePortForwardRule(rule.id, { enabled: e.target.checked })}
                  className="h-4 w-4 rounded border-slate-700 bg-slate-800 text-cyan-500 focus:ring-0"
                />

                {/* Type badge */}
                <span
                  className={`rounded px-2 py-0.5 text-[10px] font-bold font-mono uppercase ${
                    rule.forwardType === 'local'
                      ? 'bg-emerald-500/10 text-emerald-400 border border-emerald-500/20'
                      : rule.forwardType === 'remote'
                      ? 'bg-amber-500/10 text-amber-400 border border-amber-500/20'
                      : 'bg-cyan-500/10 text-cyan-400 border border-cyan-500/20'
                  }`}
                >
                  {rule.forwardType === 'dynamic' ? t('Dynamic SOCKS5') : rule.forwardType}
                </span>

                {/* Listening port: on this computer for -L / -D, on the server for -R */}
                <div
                  className="flex items-center gap-1"
                  title={
                    rule.forwardType === 'remote'
                      ? t('Port, na którym serwer SSH nasłuchuje (ssh -R port:cel)')
                      : t('Port na tym komputerze (127.0.0.1), z którym łączą się programy')
                  }
                >
                  <span className="whitespace-nowrap text-[11px] text-slate-400">
                    {rule.forwardType === 'remote' ? t('Port na serwerze:') : t('Port lokalny:')}
                  </span>
                  <input
                    type="number"
                    min={1}
                    max={MAX_PORT}
                    step={1}
                    value={rule.localPort || ''}
                    onChange={(e) => updatePortForwardRule(rule.id, { localPort: clampTyped(e.target.value, MAX_PORT) })}
                    className="w-20 rounded border border-slate-700 bg-slate-800 px-2 py-1 font-mono text-xs text-white"
                  />
                </div>

                {/* Remote Destination (for local and remote) */}
                {rule.forwardType !== 'dynamic' && (
                  <>
                    <ArrowRightLeft className="h-3.5 w-3.5 text-slate-500" />
                    <div
                      className="flex items-center gap-1 flex-1"
                      title={
                        rule.forwardType === 'remote'
                          ? t('Dokąd przekazać połączenia z serwera – adres widziany z tego komputera')
                          : t('Dokąd serwer SSH ma przekazać połączenie – adres widziany z serwera')
                      }
                    >
                      <span className="whitespace-nowrap text-[11px] text-slate-400">
                        {rule.forwardType === 'remote' ? t('Cel na tym komputerze:') : t('Cel (z serwera):')}
                      </span>
                      <input
                        type="text"
                        value={rule.remoteHost || '127.0.0.1'}
                        onChange={(e) => updatePortForwardRule(rule.id, { remoteHost: e.target.value })}
                        placeholder="127.0.0.1"
                        className="flex-1 rounded border border-slate-700 bg-slate-800 px-2 py-1 font-mono text-xs text-white"
                      />
                      <span className="text-slate-500">:</span>
                      <input
                        type="number"
                        min={1}
                        max={MAX_PORT}
                        step={1}
                        value={rule.remotePort === undefined ? 80 : rule.remotePort || ''}
                        onChange={(e) => updatePortForwardRule(rule.id, { remotePort: clampTyped(e.target.value, MAX_PORT) })}
                        className="w-20 rounded border border-slate-700 bg-slate-800 px-2 py-1 font-mono text-xs text-white"
                      />
                    </div>
                  </>
                )}

                {rule.forwardType === 'dynamic' && (
                  <span className="flex-1 text-[11px] text-slate-500 italic">
                    {t('Lokalny serwer SOCKS5 proxy dla przeglądarki lub narzędzi')}
                  </span>
                )}

                <button
                  type="button"
                  onClick={() => removePortForwardRule(rule.id)}
                  className="flex h-7 w-7 items-center justify-center rounded text-slate-500 hover:bg-red-500/10 hover:text-red-400"
                >
                  <Trash2 className="h-3.5 w-3.5" />
                </button>
              </div>
            ))}
          </div>
        )}
      </div>
  );
};
