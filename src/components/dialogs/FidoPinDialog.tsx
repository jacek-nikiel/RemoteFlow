import { useEffect, useRef, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { KeyRound } from 'lucide-react';
import { api, isTauri } from '../../services/api';
import { tn, useT } from '../../i18n';

interface PinRequest {
  id: string;
  /** Attempts left after a wrong PIN (null on the first request). */
  retries: number | null;
  /** Name of the security key ("YubiKey 5 NFC"), empty when unknown. */
  device: string;
}

/**
 * PIN of a FIDO2 security key, asked while an SSH connection waits for the key (Linux; on Windows
 * the system window asks). The PIN goes straight to the key and is not stored. Requests are
 * queued (one window at a time, each answered). Also shows the "touch your key" notice of logins
 * without a terminal (SFTP window, RDP through a jump host).
 */
export function FidoPinDialog({ unlocked }: { unlocked: boolean }) {
  const t = useT();
  const [queue, setQueue] = useState<PinRequest[]>([]);
  const [pin, setPin] = useState('');
  const [notice, setNotice] = useState<string | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const request = queue[0] ?? null;

  const unlockedRef = useRef(unlocked);
  unlockedRef.current = unlocked;

  useEffect(() => {
    if (!isTauri()) return;
    let disposed = false;
    const unlisteners: Array<() => void> = [];
    const keep = (fn: () => void) => {
      // The component may be gone before listen() resolves
      if (disposed) fn();
      else unlisteners.push(fn);
    };
    let noticeTimer: number | undefined;
    listen<PinRequest>('fido-pin-request', (event) => {
      // Never above the lock screen: a request made while locked is cancelled at once
      if (!unlockedRef.current) {
        void api.fidoPinAnswer(event.payload.id, null);
        return;
      }
      setQueue((q) => [...q, event.payload]);
    }).then(keep);
    // One request (timed out / login abandoned) or all of them (vault locked) were cancelled
    listen<string | null>('fido-pin-cancel', (event) => {
      const id = event.payload;
      setQueue((q) => (id ? q.filter((r) => r.id !== id) : []));
    }).then(keep);
    listen<string>('security-key-notice', (event) => {
      setNotice(event.payload);
      window.clearTimeout(noticeTimer);
      noticeTimer = window.setTimeout(() => setNotice(null), 15000);
    }).then(keep);
    return () => {
      disposed = true;
      window.clearTimeout(noticeTimer);
      unlisteners.forEach((fn) => fn());
    };
  }, []);

  // Locked while requests are open (the backend cancels too; this also clears the typed PIN)
  useEffect(() => {
    if (unlocked || queue.length === 0) return;
    queue.forEach((r) => void api.fidoPinAnswer(r.id, null));
    setPin('');
    setQueue([]);
  }, [unlocked, queue]);

  useEffect(() => {
    setPin('');
    if (request) input.current?.focus();
  }, [request?.id]); // eslint-disable-line react-hooks/exhaustive-deps

  const noticeBox = notice && unlocked && !request && (
    <div
      role="status"
      className="fixed bottom-6 left-1/2 z-[130] flex -translate-x-1/2 items-center gap-2 rounded-xl border border-amber-500/40 bg-slate-900/95 px-4 py-2 text-xs text-amber-200 shadow-2xl"
    >
      <KeyRound className="h-4 w-4 shrink-0 text-amber-400" />
      <span>{notice}</span>
      <button type="button" onClick={() => setNotice(null)} className="ml-2 text-slate-400 hover:text-white" aria-label={t('Zamknij')}>
        ×
      </button>
    </div>
  );

  if (!request || !unlocked) return noticeBox || null;

  const answer = (value: string | null) => {
    void api.fidoPinAnswer(request.id, value);
    setPin('');
    setQueue((q) => q.filter((r) => r.id !== request.id));
    setNotice(null);
  };

  return (
    <div className="fixed inset-0 z-[130] flex items-center justify-center bg-slate-950/80 p-4 backdrop-blur-xs">
      <form
        role="dialog"
        aria-modal="true"
        aria-labelledby="fido-pin-title"
        className="w-full max-w-sm space-y-4 rounded-2xl border border-slate-700 bg-slate-900 p-6 text-slate-200 shadow-2xl"
        onSubmit={(event) => {
          event.preventDefault();
          if (pin) answer(pin);
        }}
        onKeyDown={(event) => {
          if (event.key === 'Escape') {
            event.preventDefault();
            event.stopPropagation();
            answer(null);
          }
        }}
      >
        <h2 id="fido-pin-title" className="flex items-center gap-2 text-base font-semibold text-white">
          <KeyRound className="h-5 w-5 text-amber-400" />
          {t('PIN klucza bezpieczeństwa')}
        </h2>
        <p className="text-sm">{t('Klucz SSH wymaga weryfikacji – wpisz PIN klucza bezpieczeństwa FIDO2 (np. YubiKey). Potem dotknij klucza.')}</p>
        {request.device && <p className="text-xs text-slate-400">{t('Klucz: {name}', { name: request.device })}</p>}
        {request.retries !== null && (
          <p role="alert" className="text-sm text-red-400">
            {tn(request.retries, ['Błędny PIN – została {n} próba.', 'Błędny PIN – zostały {n} próby.', 'Błędny PIN – zostało {n} prób.'], { n: request.retries })}
          </p>
        )}
        <input
          ref={input}
          type="password"
          value={pin}
          autoComplete="off"
          onChange={(event) => setPin(event.target.value)}
          className="w-full rounded-xl border border-slate-700 bg-slate-950 px-3 py-2 text-white focus:border-cyan-500 focus:outline-hidden"
        />
        <div className="flex justify-end gap-2 border-t border-slate-800 pt-4 text-xs">
          <button type="button" onClick={() => answer(null)} className="rounded-xl border border-slate-700 px-3 py-2">
            {t('Anuluj')}
          </button>
          <button type="submit" disabled={!pin} className="rounded-xl bg-cyan-600 px-3 py-2 font-semibold text-white disabled:opacity-50">
            {t('OK')}
          </button>
        </div>
      </form>
    </div>
  );
}
