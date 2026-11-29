import { useEffect, useRef, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { KeyRound } from 'lucide-react';
import { api, isTauri } from '../../services/api';
import { tn, useT } from '../../i18n';

interface PinRequest {
  id: string;
  /** Attempts left after a wrong PIN (null on the first request). */
  retries: number | null;
}

/**
 * PIN of a FIDO2 security key, asked while an SSH connection waits for the key (Linux; on Windows
 * the system window asks). The PIN goes straight to the key and is not stored.
 */
export function FidoPinDialog() {
  const t = useT();
  const [request, setRequest] = useState<PinRequest | null>(null);
  const [pin, setPin] = useState('');
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!isTauri()) return;
    let unlisten: (() => void) | undefined;
    listen<PinRequest>('fido-pin-request', (event) => {
      setPin('');
      setRequest(event.payload);
    }).then((fn) => {
      unlisten = fn;
    });
    return () => unlisten?.();
  }, []);

  useEffect(() => {
    if (request) input.current?.focus();
  }, [request]);

  if (!request) return null;

  const answer = (value: string | null) => {
    void api.fidoPinAnswer(request.id, value);
    setPin('');
    setRequest(null);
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
