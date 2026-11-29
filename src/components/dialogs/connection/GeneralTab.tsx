import React from 'react';
import { Terminal, Monitor, Plus, Loader2, FolderDown, Check } from 'lucide-react';
import { api } from '../../../services/api';
import { JumpHostPicker } from '../JumpHostPicker';
import { clampTyped, MAX_PORT } from '../../../utils/numberInput';
import { useT } from '../../../i18n';
import type { ConnectionForm } from './useConnectionForm';

/** General tab: name, folder, protocol, address, jump host, SFTP / RDP folders. */
export const GeneralTab: React.FC<{ f: ConnectionForm }> = ({ f }) => {
  const t = useT();
  const { groups, onCreateGroup, name, setName, groupId, setGroupId, isAddingGroup, setIsAddingGroup, newGroupName, setNewGroupName, newGroupParentId, setNewGroupParentId, creatingGroup, groupError, setGroupError, protocol, host, setHost, port, setPort, jumpHostId, setJumpHostId, defaultDownloadDir, setDefaultDownloadDir, sftpLocalDir, setSftpLocalDir, sftpRemoteDir, setSftpRemoteDir, jumpCandidates, jumpPath, handleCreateGroup, handleProtocolChange } = f;
  return (
      <div className="space-y-4">
        <div className="grid grid-cols-2 gap-4">
          <div>
            <label className="block text-xs font-semibold text-slate-300">
              {t('Nazwa wyświetlana')}
            </label>
            <input
              type="text"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder={t('np. web-prod-01 (Nginx)')}
              required
              className="mt-1.5 w-full rounded-lg border border-slate-700 bg-slate-800/80 px-3 py-2 text-xs text-white placeholder-slate-500 focus:border-cyan-500 focus:outline-none"
            />
          </div>
          <div>
            <label className="block text-xs font-semibold text-slate-300">
              {t('Folder / Grupa')}
            </label>
            <div className="mt-1.5 flex items-center gap-1.5">
              <select
                value={groupId || ''}
                onChange={(e) => setGroupId(e.target.value || null)}
                className="min-w-0 flex-1 rounded-lg border border-slate-700 bg-slate-800/80 px-3 py-2 text-xs text-white focus:border-cyan-500 focus:outline-none"
              >
                <option value="">{t('(Brak - poziom główny)')}</option>
                {groups.map((g) => (
                  <option key={g.id} value={g.id}>
                    {g.name}
                  </option>
                ))}
              </select>
              {onCreateGroup && (
                <button
                  type="button"
                  title={t('Dodaj nową grupę')}
                  onClick={() => {
                    setIsAddingGroup((v) => !v);
                    setNewGroupName('');
                    setNewGroupParentId(groupId);
                    setGroupError(null);
                  }}
                  className={`shrink-0 rounded-lg border px-2 py-2 text-xs transition-colors ${
                    isAddingGroup
                      ? 'border-cyan-500 bg-cyan-500/10 text-cyan-300'
                      : 'border-slate-700 bg-slate-800 text-slate-300 hover:bg-slate-700 hover:text-white'
                  }`}
                >
                  <Plus className="h-3.5 w-3.5" />
                </button>
              )}
            </div>
            {isAddingGroup && onCreateGroup && (
              <div className="mt-2 space-y-2 rounded-lg border border-cyan-800/40 bg-slate-950/60 p-2.5">
                <input
                  type="text"
                  autoFocus
                  value={newGroupName}
                  onChange={(e) => setNewGroupName(e.target.value)}
                  onKeyDown={(e) => {
                    // Do not submit the whole connection form with Enter
                    if (e.key === 'Enter') {
                      e.preventDefault();
                      handleCreateGroup();
                    } else if (e.key === 'Escape') {
                      e.preventDefault();
                      e.stopPropagation();
                      setIsAddingGroup(false);
                    }
                  }}
                  placeholder={t('Nazwa nowej grupy...')}
                  className="w-full rounded-md border border-slate-700 bg-slate-800 px-2.5 py-1.5 text-xs text-white placeholder-slate-500 focus:border-cyan-500 focus:outline-none"
                />
                <select
                  value={newGroupParentId || ''}
                  onChange={(e) => setNewGroupParentId(e.target.value || null)}
                  className="w-full rounded-md border border-slate-700 bg-slate-800 px-2.5 py-1.5 text-[11px] text-slate-300 focus:border-cyan-500 focus:outline-none"
                >
                  <option value="">{t('Grupa nadrzędna: (brak - poziom główny)')}</option>
                  {groups.map((g) => (
                    <option key={g.id} value={g.id}>
                      {t('Grupa nadrzędna: {name}', { name: g.name })}
                    </option>
                  ))}
                </select>
                {groupError && <div className="text-[11px] text-red-400">{groupError}</div>}
                <div className="flex justify-end gap-1.5">
                  <button
                    type="button"
                    onClick={() => setIsAddingGroup(false)}
                    className="rounded-md border border-slate-700 px-2.5 py-1 text-[11px] text-slate-300 hover:bg-slate-800"
                  >
                    {t('Anuluj')}
                  </button>
                  <button
                    type="button"
                    disabled={creatingGroup || !newGroupName.trim()}
                    onClick={handleCreateGroup}
                    className="flex items-center gap-1 rounded-md bg-cyan-600 px-2.5 py-1 text-[11px] font-semibold text-white hover:bg-cyan-500 disabled:opacity-50"
                  >
                    {creatingGroup ? <Loader2 className="h-3 w-3 animate-spin" /> : <Check className="h-3 w-3" />}
                    {t('Utwórz i wybierz')}
                  </button>
                </div>
              </div>
            )}
          </div>
        </div>

        {/* Protocol selector */}
        <div>
          <label className="block text-xs font-semibold text-slate-300 mb-1.5">
            {t('Protokół połączenia')}
          </label>
          <div className="grid grid-cols-2 gap-3">
            <button
              type="button"
              onClick={() => handleProtocolChange('ssh')}
              className={`flex items-center gap-3 rounded-xl border p-3 text-left transition-all ${
                protocol === 'ssh'
                  ? 'border-emerald-500 bg-emerald-500/10 text-white shadow-sm'
                  : 'border-slate-800 bg-slate-800/40 text-slate-400 hover:border-slate-700'
              }`}
            >
              <Terminal className="h-5 w-5 text-emerald-400" />
              <div>
                <div className="text-xs font-semibold">{t('SSH (Terminal & Tunele)')}</div>
                <div className="text-[10px] text-slate-400">
                  {t('Port 22, klucze, certyfikaty, SOCKS5')}
                </div>
              </div>
            </button>

            <button
              type="button"
              onClick={() => handleProtocolChange('rdp')}
              className={`flex items-center gap-3 rounded-xl border p-3 text-left transition-all ${
                protocol === 'rdp'
                  ? 'border-blue-500 bg-blue-500/10 text-white shadow-sm'
                  : 'border-slate-800 bg-slate-800/40 text-slate-400 hover:border-slate-700'
              }`}
            >
              <Monitor className="h-5 w-5 text-blue-400" />
              <div>
                <div className="text-xs font-semibold">{t('RDP (Pulpit Zdalny Windows)')}</div>
                <div className="text-[10px] text-slate-400">
                  {t('Port 3389, graficzny interfejs, schowek')}
                </div>
              </div>
            </button>
          </div>
        </div>

        {/* Host & Port */}
        <div className="grid grid-cols-3 gap-4">
          <div className="col-span-2">
            <label className="block text-xs font-semibold text-slate-300">
              {t('Adres Hosta (IP lub domena)')}
            </label>
            <input
              type="text"
              value={host}
              onChange={(e) => setHost(e.target.value)}
              placeholder={t('192.168.1.100 lub server.domain.com')}
              required
              className="mt-1.5 w-full rounded-lg border border-slate-700 bg-slate-800/80 px-3 py-2 text-xs text-white placeholder-slate-500 focus:border-cyan-500 focus:outline-none"
            />
          </div>
          <div>
            <label className="block text-xs font-semibold text-slate-300">
              {t('Port')}
            </label>
            <input
              type="number"
              min={1}
              max={MAX_PORT}
              step={1}
              value={port || ''}
              onChange={(e) => setPort(clampTyped(e.target.value, MAX_PORT))}
              className="mt-1.5 w-full rounded-lg border border-slate-700 bg-slate-800/80 px-3 py-2 text-xs text-white focus:border-cyan-500 focus:outline-none"
            />
          </div>
        </div>

        {(
          <div>
            <label htmlFor="conn-jump-host" className="block text-xs font-semibold text-slate-300">
              {t('Serwer pośredniczący (jump host)')}
            </label>
            <JumpHostPicker
              id="conn-jump-host"
              value={jumpHostId}
              onChange={setJumpHostId}
              candidates={jumpCandidates}
              groups={groups}
            />
            <p className="mt-1 text-[10px] text-slate-500">
              {jumpPath
                ? t('Droga: {path}', { path: jumpPath })
                : protocol === 'rdp'
                  ? t('Pulpit zdalny przez tunel SSH: połączenie idzie przez wybrany zapisany serwer SSH (bastion), który używa swoich danych logowania.')
                  : t('Jak ssh -J: połączenie idzie przez wybrany zapisany serwer SSH (bastion), który używa swoich danych logowania.')}
            </p>
          </div>
        )}

        {protocol === 'ssh' ? (
          /* SFTP start folders (per connection) */
          <div className="rounded-xl border border-slate-800 bg-slate-950/60 p-3.5 space-y-2.5">
            <div className="flex items-center justify-between">
              <label className="text-xs font-semibold text-slate-200 flex items-center gap-1.5">
                <FolderDown className="h-4 w-4 text-emerald-400" />
                <span>{t('Katalogi startowe SFTP')}</span>
              </label>
              {(sftpLocalDir || sftpRemoteDir) && (
                <button
                  type="button"
                  onClick={() => {
                    setSftpLocalDir('');
                    setSftpRemoteDir('');
                  }}
                  className="text-[10px] text-slate-400 hover:text-rose-300 transition-colors"
                >
                  {t('Przywróć katalogi domowe')}
                </button>
              )}
            </div>
            <div className="space-y-1">
              <div className="text-[11px] text-slate-400">{t('Ten komputer')}</div>
              <div className="flex items-center gap-2">
                <input
                  type="text"
                  value={sftpLocalDir}
                  onChange={(e) => setSftpLocalDir(e.target.value)}
                  placeholder={t('Domyślnie: katalog domowy')}
                  className="flex-1 rounded-lg border border-slate-700 bg-slate-800/80 px-3 py-1.5 font-mono text-xs text-white placeholder-slate-500 focus:border-cyan-500 focus:outline-none"
                />
                <button
                  type="button"
                  onClick={async () => {
                    const folder = await api.pickLocalFolder();
                    if (folder) setSftpLocalDir(folder);
                  }}
                  className="rounded-lg border border-slate-700 bg-slate-800 px-3 py-1.5 text-xs font-medium text-slate-200 hover:bg-slate-700 hover:text-white transition-colors shrink-0"
                >
                  {t('Wybierz folder...')}
                </button>
              </div>
            </div>
            <div className="space-y-1">
              <div className="text-[11px] text-slate-400">{t('Serwer')}</div>
              <input
                type="text"
                value={sftpRemoteDir}
                onChange={(e) => setSftpRemoteDir(e.target.value)}
                placeholder={t('Domyślnie: katalog domowy użytkownika połączenia')}
                className="w-full flex-1 rounded-lg border border-slate-700 bg-slate-800/80 px-3 py-1.5 font-mono text-xs text-white placeholder-slate-500 focus:border-cyan-500 focus:outline-none"
              />
            </div>
            <p className="text-[10px] leading-relaxed text-slate-500">
              {t('Bieżące katalogi można też zapamiętać przyciskiem z pinezką w oknie SFTP.')}
            </p>
          </div>
        ) : (
          /* RDP: local folder for files exchanged with the remote session */
          <div className="rounded-xl border border-slate-800 bg-slate-950/60 p-3.5 space-y-2.5">
            <div className="flex items-center justify-between">
              <label className="text-xs font-semibold text-slate-200 flex items-center gap-1.5">
                <FolderDown className="h-4 w-4 text-emerald-400" />
                <span>{t('Folder wymiany plików (RDP)')}</span>
              </label>
              {defaultDownloadDir && (
                <button
                  type="button"
                  onClick={() => setDefaultDownloadDir('')}
                  className="text-[10px] text-slate-400 hover:text-rose-300 transition-colors"
                >
                  {t('Wyczyść (użyj systemowego ~/Downloads)')}
                </button>
              )}
            </div>
            <div className="flex items-center gap-2">
              <input
                type="text"
                value={defaultDownloadDir}
                onChange={(e) => setDefaultDownloadDir(e.target.value)}
                placeholder={t('Domyślnie: ~/Downloads (pozostaw puste lub wybierz folder)')}
                className="flex-1 rounded-lg border border-slate-700 bg-slate-800/80 px-3 py-1.5 font-mono text-xs text-white placeholder-slate-500 focus:border-cyan-500 focus:outline-none"
              />
              <button
                type="button"
                onClick={async () => {
                  const folder = await api.pickLocalFolder();
                  if (folder) setDefaultDownloadDir(folder);
                }}
                className="rounded-lg border border-slate-700 bg-slate-800 px-3 py-1.5 text-xs font-medium text-slate-200 hover:bg-slate-700 hover:text-white transition-colors shrink-0"
              >
                {t('Wybierz folder...')}
              </button>
            </div>
          </div>
        )}
      </div>
  );
};
