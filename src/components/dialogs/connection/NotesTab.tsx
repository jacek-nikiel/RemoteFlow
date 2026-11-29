import React from 'react';

import { useT } from '../../../i18n';
import type { ConnectionForm } from './useConnectionForm';

/** Tags and notes tab. */
export const NotesTab: React.FC<{ f: ConnectionForm }> = ({ f }) => {
  const t = useT();
  const { tagsInput, setTagsInput, notes, setNotes } = f;
  return (
      <div className="space-y-4">
        <div>
          <label className="block text-xs font-semibold text-slate-300">
            {t('Tagi (rozdzielane przecinkami)')}
          </label>
          <input
            type="text"
            value={tagsInput}
            onChange={(e) => setTagsInput(e.target.value)}
            placeholder={t('web, staging, nginx, k8s, dmz')}
            className="mt-1.5 w-full rounded-lg border border-slate-700 bg-slate-800/80 px-3 py-2 text-xs text-white placeholder-slate-500 focus:border-cyan-500 focus:outline-none"
          />
        </div>

        <div>
          <label className="block text-xs font-semibold text-slate-300">
            {t('Notatki administracyjne')}
          </label>
          <textarea
            rows={6}
            value={notes}
            onChange={(e) => setNotes(e.target.value)}
            placeholder={t('Wprowadź instrukcje, procedury serwisowe, dane kontaktowe...')}
            className="mt-1.5 w-full rounded-lg border border-slate-700 bg-slate-800/80 px-3 py-2 text-xs text-white placeholder-slate-500 focus:border-cyan-500 focus:outline-none"
          />
        </div>
      </div>
  );
};
