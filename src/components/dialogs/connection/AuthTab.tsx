import React from 'react';
import { Eye, EyeOff, Shield, Loader2, KeyRound } from 'lucide-react';
import { normalizeRdpIdentity, rdpLoginLabel } from '../../../utils/rdpIdentity';
import { SshKeyFields } from '../SshKeyFields';
import { useT } from '../../../i18n';
import type { ConnectionForm } from './useConnectionForm';

/** Authentication tab: saved credential, user name, password, SSH keys and certificates. */
export const AuthTab: React.FC<{ f: ConnectionForm }> = ({ f }) => {
  const t = useT();
  const { editingConnection, credentials, credentialId, setCredentialId, protocol, username, setUsername, password, setPassword, showPassword, setShowPassword, revealingPassword, sshAuthType, setSshAuthType, privateKey, setPrivateKey, passphrase, setPassphrase, certificateContent, setCertificateContent, keyInputMode, setKeyInputMode, keyFilePath, setKeyFilePath, promptKeyPassphrase, setPromptKeyPassphrase, certInputMode, setCertInputMode, certFilePath, setCertFilePath, rdpDomain, setRdpDomain, setError, handleRevealPassword } = f;
  return (
      <div className="space-y-4">
        {/* Reusable Credentials Selector */}
        <div className="rounded-xl border border-slate-800 bg-slate-950/60 p-4">
          <div className="flex items-center justify-between mb-2">
            <div className="flex items-center gap-2 text-xs font-semibold text-slate-200">
              <KeyRound className="h-4 w-4 text-cyan-400" />
              <span>{t('Współdzielone poświadczenia')}</span>
            </div>
            {credentialId && (
              <button
                type="button"
                onClick={() => setCredentialId(null)}
                className="text-[11px] text-slate-400 hover:text-red-400 transition-colors"
              >
                {t('Odłącz poświadczenie')}
              </button>
            )}
          </div>

          <p className="text-[11px] text-slate-400 mb-3">
            {t('Możesz wybrać zdefiniowane poświadczenie i współdzielić je pomiędzy połączeniami lub wprowadzić dane jednorazowo poniżej.')}
          </p>

          <select
            value={credentialId || ''}
            onChange={(e) => {
              const id = e.target.value || null;
              setCredentialId(id);
              if (id) {
                const cred = credentials.find((c) => c.id === id);
                if (cred) {
                  if (cred.username && (!username || username === 'root')) {
                    setUsername(cred.username);
                  }
                  setSshAuthType(cred.authType);
                }
              }
            }}
            className="w-full rounded-lg border border-slate-700 bg-slate-800/80 px-3 py-2 text-xs text-white focus:border-cyan-500 focus:outline-none"
          >
            <option value="">{t('(Brak - wprowadź dane jednorazowo poniżej)')}</option>
            {credentials.map((c) => (
              <option key={c.id} value={c.id}>
                {c.name} — {c.username} ({c.authType === 'password' ? t('Hasło') : c.authType === 'key' ? t('Klucz prywatny') : c.authType === 'agent' ? t('Agent SSH') : t('Certyfikat')})
              </option>
            ))}
          </select>

          {credentialId && (() => {
            const selected = credentials.find((c) => c.id === credentialId);
            if (!selected) return null;
            return (
              <div className="mt-3 flex items-center gap-2 rounded-lg border border-cyan-500/30 bg-cyan-500/10 p-2.5 text-xs text-cyan-300">
                <KeyRound className="h-4 w-4 shrink-0 text-cyan-400" />
                <div className="min-w-0 flex-1">
                  <span className="font-semibold text-white">{selected.name}</span>
                  <span className="text-slate-300"> ({selected.username})</span>
                  <span className="ml-2 rounded bg-cyan-900/50 px-1.5 py-0.5 text-[10px] text-cyan-200 uppercase font-mono">
                    {selected.authType}
                  </span>
                </div>
              </div>
            );
          })()}
        </div>

        <div className="rounded-xl border border-slate-800 bg-slate-950/40 p-4">
          <div className="flex items-center gap-2 text-xs font-semibold text-cyan-400 mb-3">
            <Shield className="h-4 w-4" />
            {t('Wszystkie dane uwierzytelniające są szyfrowane AES-256-GCM')}
          </div>

          <div className="grid grid-cols-2 gap-4">
            <div>
              <label className="block text-xs font-semibold text-slate-300">
                {t('Nazwa użytkownika')}
              </label>
              <input
                type="text"
                value={username}
                onChange={(e) => setUsername(e.target.value)}
                placeholder={t('np. root, admin, administrator')}
                className="mt-1.5 w-full rounded-lg border border-slate-700 bg-slate-800/80 px-3 py-2 text-xs text-white focus:border-cyan-500 focus:outline-none"
              />
            </div>

            {/* Password with Reveal Button (Założenie 7) */}
            <div>
              <div className="flex items-center justify-between">
                <label className="block text-xs font-semibold text-slate-300">
                  {t('Hasło')}
                </label>
                {editingConnection && (
                  <button
                    type="button"
                    onClick={handleRevealPassword}
                    disabled={revealingPassword}
                    className="inline-flex items-center gap-1 text-[11px] text-cyan-400 hover:text-cyan-300"
                  >
                    {revealingPassword ? (
                      <Loader2 className="h-3 w-3 animate-spin" />
                    ) : showPassword ? (
                      <EyeOff className="h-3 w-3" />
                    ) : (
                      <Eye className="h-3 w-3" />
                    )}
                    {showPassword ? t('Ukryj hasło') : t('Pokaż hasło')}
                  </button>
                )}
              </div>
              <div className="relative mt-1.5">
                <input
                  type={showPassword ? 'text' : 'password'}
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  placeholder={
                    editingConnection?.passwordEncrypted
                      ? showPassword ? password : t('•••••••••••• (Zapisane w sejfie)')
                      : t('Wprowadź hasło...')
                  }
                  className="w-full rounded-lg border border-slate-700 bg-slate-800/80 px-3 py-2 pr-10 text-xs text-white placeholder-slate-500 focus:border-cyan-500 focus:outline-none"
                />
                <button
                  type="button"
                  onClick={() => setShowPassword(!showPassword)}
                  className="absolute right-2.5 top-1/2 -translate-y-1/2 text-slate-400 hover:text-slate-200"
                >
                  {showPassword ? <EyeOff className="h-4 w-4" /> : <Eye className="h-4 w-4" />}
                </button>
              </div>
            </div>
          </div>

          {protocol === 'rdp' && (() => {
            const cred = credentialId ? credentials.find((c) => c.id === credentialId) : undefined;
            const effectiveUser = cred?.username || username;
            const login = rdpLoginLabel(effectiveUser, rdpDomain);
            const effectiveDomain = normalizeRdpIdentity(effectiveUser, rdpDomain).domain ?? '';
            // The separate field is not used when the user name already decides the domain
            const ignored =
              rdpDomain.trim() !== '' && effectiveDomain.toLowerCase() !== rdpDomain.trim().toLowerCase();
            return (
              <div className="mt-4">
                <label className="block text-xs font-semibold text-slate-300">
                  {t('Domena Windows')} <span className="font-normal text-slate-500">{t('(opcjonalnie)')}</span>
                </label>
                <input
                  type="text"
                  value={rdpDomain}
                  onChange={(e) => setRdpDomain(e.target.value)}
                  placeholder={t('np. CORP lub corp.local – puste dla konta lokalnego')}
                  className="mt-1.5 w-full rounded-lg border border-slate-700 bg-slate-800/80 px-3 py-2 text-xs text-white placeholder-slate-500 focus:border-cyan-500 focus:outline-none"
                />
                <p className="mt-1.5 text-[11px] leading-relaxed text-slate-500">
                  {t('Domenę można też wpisać w nazwie użytkownika:')} <span className="font-mono text-slate-400">CORP\jan</span> {t('lub')}{' '}
                  <span className="font-mono text-slate-400">jan@corp.local</span>. {t('Konto lokalne serwera:')}{' '}
                  <span className="font-mono text-slate-400">.\administrator</span>.
                </p>
                {login && (
                  <p className="mt-1 text-[11px] text-slate-400">
                    {t('Logowanie jako:')} <span className="font-mono text-cyan-300">{login}</span>
                    {ignored && (
                      <span className="text-amber-300/90"> {t('(pole „Domena” jest pomijane, bo nazwa użytkownika już ją określa)')}</span>
                    )}
                  </p>
                )}
              </div>
            );
          })()}
        </div>

        {/* SSH Specific Auth: Keys & Certs (Założenie 4) */}
        {protocol === 'ssh' && (
          <SshKeyFields
            authType={sshAuthType}
            setAuthType={setSshAuthType}
            privateKey={privateKey}
            setPrivateKey={setPrivateKey}
            keyInputMode={keyInputMode}
            setKeyInputMode={setKeyInputMode}
            keyFilePath={keyFilePath}
            setKeyFilePath={setKeyFilePath}
            passphrase={passphrase}
            setPassphrase={setPassphrase}
            promptKeyPassphrase={promptKeyPassphrase}
            setPromptKeyPassphrase={setPromptKeyPassphrase}
            hasStoredPassphrase={Boolean(editingConnection?.privateKeyPassphraseEncrypted)}
            certificateContent={certificateContent}
            setCertificateContent={setCertificateContent}
            certInputMode={certInputMode}
            setCertInputMode={setCertInputMode}
            certFilePath={certFilePath}
            setCertFilePath={setCertFilePath}
            setError={setError}
          />
        )}
      </div>
  );
};
