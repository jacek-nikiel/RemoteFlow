import React, { useCallback, useEffect, useRef, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { AlertTriangle, Check, Copy, ExternalLink, Loader2, RefreshCw, ShieldCheck } from 'lucide-react';
import { SessionInfo } from '../../types';
import { api } from '../../services/api';
import { useT } from '../../i18n';

/**
 * RDP session through an RD Gateway. The embedded web client cannot use RD Gateways, so the
 * session opens in the system client (Windows: mstsc, Linux: FreeRDP in its own window), which
 * connects through the gateway (session/rdp.rs). The tab shows its state and output.
 */

type Status = 'idle' | 'starting' | 'connected' | 'disconnected' | 'error';

export const GatewayRdpViewer: React.FC<{ session: SessionInfo; isActive: boolean }> = ({ session, isActive }) => {
  const t = useT();
  const sid = session.sessionId;
  const [status, setStatus] = useState<Status>('idle');
  const [logs, setLogs] = useState<string[]>([]);
  const [copied, setCopied] = useState(false);
  const launchedRef = useRef(false);
  const gateway = session.rdpSettings?.gateway?.host || '';
  const isWindows = typeof navigator !== 'undefined' && /Windows/i.test(navigator.userAgent);

  useEffect(() => {
    const unData = listen<string>(`rdp-data-${sid}`, (e) => {
      setLogs((l) => [...l.slice(-80), String(e.payload)]);
    });
    const unStatus = listen<string>(`rdp-status-${sid}`, (e) => {
      if (e.payload === 'connected') setStatus('connected');
      else if (e.payload === 'error') setStatus('error');
      else if (e.payload === 'disconnected') setStatus('disconnected');
    });
    return () => {
      unData.then((f) => f());
      unStatus.then((f) => f());
    };
  }, [sid]);

  const launch = useCallback(() => {
    setStatus('starting');
    setLogs([]);
    api.launchExternalRdp(session).catch((err: any) => {
      setLogs((l) => [...l, `❌ ${String(err?.message || err)}`]);
      setStatus('error');
    });
  }, [session]);

  // Opened once, when the tab is first shown
  useEffect(() => {
    if (!isActive || launchedRef.current) return;
    launchedRef.current = true;
    launch();
  }, [isActive, launch]);

  const running = status === 'starting' || status === 'connected';
  const clientName = isWindows ? 'mstsc' : 'FreeRDP';

  return (
    <div className="flex h-full w-full flex-col items-center justify-center gap-4 bg-rdp-bg p-6 text-center">
      <div className="flex h-14 w-14 items-center justify-center rounded-2xl border border-cyan-500/30 bg-cyan-500/10 text-cyan-300">
        {status === 'starting' ? <Loader2 className="h-7 w-7 animate-spin" /> : status === 'error' ? <AlertTriangle className="h-7 w-7 text-red-400" /> : <ShieldCheck className="h-7 w-7" />}
      </div>
      <div>
        <h3 className="text-base font-semibold text-white">{session.title}</h3>
        <p className="mt-1 font-mono text-xs text-slate-400">
          {session.host}:{session.port}
        </p>
        <p className="mt-1 text-xs text-slate-400">{t('przez bramę RD {gateway}', { gateway })}</p>
      </div>
      <p className="max-w-lg text-xs text-slate-300" role="status">
        {status === 'starting' && t('Uruchamianie klienta {client}...', { client: clientName })}
        {status === 'connected' && t('Sesja jest otwarta w osobnym oknie ({client}). Poświadczenia bramy, jeśli trzeba, podajesz w tym oknie.', { client: clientName })}
        {status === 'disconnected' && t('Okno sesji zostało zamknięte.')}
        {status === 'error' && t('Nie udało się połączyć przez bramę RD.')}
      </p>
      {!running && status !== 'idle' && (
        <button
          type="button"
          onClick={launch}
          className="flex items-center gap-1.5 rounded-xl bg-blue-600 px-4 py-2 text-xs font-semibold text-white hover:bg-blue-500"
        >
          {status === 'error' ? <RefreshCw className="h-3.5 w-3.5" /> : <ExternalLink className="h-3.5 w-3.5" />}
          {status === 'error' ? t('Połącz ponownie') : t('Otwórz ponownie')}
        </button>
      )}
      {logs.length > 0 && (
        <div className="relative w-full max-w-2xl">
          <pre className="max-h-48 select-text overflow-auto whitespace-pre-wrap break-all rounded-lg border border-slate-800 bg-slate-900/80 p-2.5 pr-8 text-left font-mono text-[10px] text-slate-400">
            {logs.slice(-12).join('\n')}
          </pre>
          <button
            type="button"
            title={t('Kopiuj treść błędu')}
            onClick={() => {
              api.clipboardWriteText(logs.join('\n')).catch(() => {});
              setCopied(true);
              setTimeout(() => setCopied(false), 1500);
            }}
            className="absolute right-1.5 top-1.5 rounded p-1 text-slate-500 hover:bg-slate-800 hover:text-white"
          >
            {copied ? <Check className="h-3.5 w-3.5 text-emerald-400" /> : <Copy className="h-3.5 w-3.5" />}
          </button>
        </div>
      )}
    </div>
  );
};
