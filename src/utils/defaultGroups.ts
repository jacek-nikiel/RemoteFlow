import { Group } from '../types';
import { t } from '../i18n';

/**
 * The starter folders of a new vault (ids from auth/mod.rs). Until the user renames them they
 * are shown in the interface language – a vault created in Polish shows them in English too,
 * and the other way round.
 */
const STARTER: Record<string, { pl: string; en: string; label: () => string }> = {
  'group-prod': { pl: 'Produkcja (Linux/SSH)', en: 'Production (Linux/SSH)', label: () => t('Produkcja (Linux/SSH)') },
  'group-rdp': { pl: 'Serwery Windows (RDP)', en: 'Windows servers (RDP)', label: () => t('Serwery Windows (RDP)') },
  'group-tunnels': { pl: 'Tunele & Bastion', en: 'Tunnels & bastion', label: () => t('Tunele & Bastion') },
};

export function localizeStarterGroups(groups: Group[]): Group[] {
  return groups.map((g) => {
    const s = STARTER[g.id];
    return s && (g.name === s.pl || g.name === s.en) ? { ...g, name: s.label() } : g;
  });
}
