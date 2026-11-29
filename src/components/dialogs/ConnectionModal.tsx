import React from 'react';
import { X, Terminal, Monitor, Loader2 } from 'lucide-react';
import { ConnectionModalProps, useConnectionForm } from './connection/useConnectionForm';
import { GeneralTab } from './connection/GeneralTab';
import { AuthTab } from './connection/AuthTab';
import { TunnelsTab } from './connection/TunnelsTab';
import { RdpTab } from './connection/RdpTab';
import { NotesTab } from './connection/NotesTab';

export const ConnectionModal: React.FC<ConnectionModalProps> = (props) => {
  const f = useConnectionForm(props);
  const { isOpen, onClose, editingConnection, t, activeTab, setActiveTab, protocol, portForwarding, saving, error, handleSubmit } = f;

  if (!isOpen) return null;


  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-slate-950/80 backdrop-blur-sm p-4">
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="connection-modal-title"
        onKeyDown={(e) => {
          // Esc closes like the X button – unless a field handled it (lists, the new-folder field)
          if (e.key === 'Escape' && !e.defaultPrevented && !saving) {
            e.stopPropagation();
            onClose();
          }
        }}
        className="flex h-[88vh] w-full max-w-3xl flex-col rounded-2xl border border-slate-800 bg-slate-900 shadow-2xl overflow-hidden"
      >
        {/* Modal Header */}
        <div className="flex h-14 items-center justify-between border-b border-slate-800 px-6 bg-slate-900/80">
          <div className="flex items-center gap-2.5">
            <div
              className={`flex h-8 w-8 items-center justify-center rounded-lg ${
                protocol === 'ssh'
                  ? 'bg-emerald-500/10 text-emerald-400'
                  : 'bg-blue-500/10 text-blue-400'
              }`}
            >
              {protocol === 'ssh' ? <Terminal className="h-4 w-4" /> : <Monitor className="h-4 w-4" />}
            </div>
            <div>
              <h2 id="connection-modal-title" className="text-sm font-bold text-white">
                {editingConnection ? t('Edytuj połączenie') : t('Nowe połączenie')}
              </h2>
              <p className="text-[11px] text-slate-400">
                {t('Konfiguracja hosta, poświadczeń i tuneli')}
              </p>
            </div>
          </div>
          <button
            onClick={onClose}
            className="flex h-7 w-7 items-center justify-center rounded-lg text-slate-400 hover:bg-slate-800 hover:text-white"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Modal Tabs */}
        <div className="flex border-b border-slate-800 bg-slate-950/60 px-6 gap-2 text-xs font-medium">
          <button
            onClick={() => setActiveTab('general')}
            className={`border-b-2 py-2.5 px-3 transition-colors ${
              activeTab === 'general'
                ? 'border-cyan-400 text-white font-semibold'
                : 'border-transparent text-slate-400 hover:text-slate-200'
            }`}
          >
            {t('Ogólne')}
          </button>
          <button
            onClick={() => setActiveTab('auth')}
            className={`border-b-2 py-2.5 px-3 transition-colors ${
              activeTab === 'auth'
                ? 'border-cyan-400 text-white font-semibold'
                : 'border-transparent text-slate-400 hover:text-slate-200'
            }`}
          >
            {t('Uwierzytelnianie & Klucze')}
          </button>
          {protocol === 'ssh' && (
            <button
              onClick={() => setActiveTab('tunnels')}
              className={`border-b-2 py-2.5 px-3 transition-colors ${
                activeTab === 'tunnels'
                  ? 'border-cyan-400 text-white font-semibold'
                  : 'border-transparent text-slate-400 hover:text-slate-200'
              }`}
            >
              {t('Tunele SSH ({n})', { n: portForwarding.length })}
            </button>
          )}
          {protocol === 'rdp' && (
            <button
              onClick={() => setActiveTab('rdp')}
              className={`border-b-2 py-2.5 px-3 transition-colors ${
                activeTab === 'rdp'
                  ? 'border-cyan-400 text-white font-semibold'
                  : 'border-transparent text-slate-400 hover:text-slate-200'
              }`}
            >
              {t('Ustawienia RDP')}
            </button>
          )}
          <button
            onClick={() => setActiveTab('notes')}
            className={`border-b-2 py-2.5 px-3 transition-colors ${
              activeTab === 'notes'
                ? 'border-cyan-400 text-white font-semibold'
                : 'border-transparent text-slate-400 hover:text-slate-200'
            }`}
          >
            {t('Tagi & Notatki')}
          </button>
        </div>

        {/* Tab Content */}
        <form onSubmit={handleSubmit} className="flex flex-1 flex-col justify-between overflow-hidden">
          <div className="flex-1 overflow-y-auto p-6 space-y-4">
            {error && (
              <div className="rounded-lg border border-red-500/30 bg-red-500/10 p-3 text-xs text-red-400">
                {error}
              </div>
            )}

            {/* TAB: GENERAL */}
            {activeTab === 'general' && (
              <GeneralTab f={f} />
            )}

            {/* TAB: AUTH & CREDENTIALS (Założenie 7: Podgląd hasła) */}
            {activeTab === 'auth' && (
              <AuthTab f={f} />
            )}

            {/* TAB: SSH TUNNELS / PORT FORWARDING (Założenie 4) */}
            {activeTab === 'tunnels' && protocol === 'ssh' && (
              <TunnelsTab f={f} />
            )}

            {/* TAB: RDP SETTINGS */}
            {activeTab === 'rdp' && protocol === 'rdp' && (
              <RdpTab f={f} />
            )}

            {/* TAB: NOTES & TAGS */}
            {activeTab === 'notes' && (
              <NotesTab f={f} />
            )}
          </div>

          {/* Modal Footer */}
          <div className="flex items-center justify-between border-t border-slate-800 bg-slate-900 px-6 py-3">
            <span className="text-[11px] text-slate-500">
              {editingConnection ? `ID: ${editingConnection.id}` : t('Nowy wpis w bazie')}
            </span>
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={onClose}
                className="rounded-lg border border-slate-700 px-4 py-2 text-xs font-medium text-slate-300 hover:bg-slate-800 transition-colors"
              >
                {t('Anuluj')}
              </button>
              <button
                type="submit"
                disabled={saving}
                className="flex items-center gap-1.5 rounded-lg bg-gradient-to-r from-cyan-600 to-blue-600 px-5 py-2 text-xs font-semibold text-white shadow-md shadow-cyan-600/25 hover:opacity-95 disabled:opacity-50 transition-all"
              >
                {saving && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                {t('Zapisz połączenie')}
              </button>
            </div>
          </div>
        </form>
      </div>
    </div>
  );
};
