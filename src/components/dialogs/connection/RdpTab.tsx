import React from 'react';
import { clampTyped, MAX_RDP_SIZE, MIN_RDP_SIZE } from '../../../utils/numberInput';
import { useT } from '../../../i18n';
import type { ConnectionForm } from './useConnectionForm';

const inputClass =
  'mt-1.5 w-full rounded-lg border border-slate-700 bg-slate-800/80 px-3 py-2 text-xs text-white focus:border-cyan-500 focus:outline-none';

/** RDP settings tab: resolution, domain, clipboard, sound, RD Gateway. */
export const RdpTab: React.FC<{ f: ConnectionForm }> = ({ f }) => {
  const t = useT();
  const { rdpWidth, setRdpWidth, rdpHeight, setRdpHeight, rdpSound, setRdpSound, rdpClipboard, setRdpClipboard, rdpLegacyGraphics, setRdpLegacyGraphics, rdpAutoResolution, setRdpAutoResolution } = f;
  const { gwEnabled, setGwEnabled, gwHost, setGwHost, gwSameCredentials, setGwSameCredentials, gwUsername, setGwUsername, gwDomain, setGwDomain, gwPassword, setGwPassword } = f;
  const savedGatewayPassword = !!f.editingConnection?.rdpGatewayPasswordEncrypted;
  return (
      <div className="space-y-4">
        <div className="space-y-1.5">
          <span className="block text-xs font-semibold text-slate-300">{t('Rozdzielczość')}</span>
          <label className="flex items-start gap-2 cursor-pointer">
            <input
              type="radio"
              name="rdp-resolution-mode"
              checked={rdpAutoResolution}
              onChange={() => setRdpAutoResolution(true)}
              className="mt-0.5 h-3.5 w-3.5 border-slate-700 bg-slate-800 text-cyan-500 focus:ring-0"
            />
            <span className="text-xs text-slate-300">
              {t('Dopasuj do okna (Auto)')}
              <span className="block text-[10px] text-slate-500">
                {t('Pulpit ma rozmiar zakładki i zmienia się razem z nią; na ekranach o dużej gęstości (np. 4K ze skalowaniem) w pełnej rozdzielczości ekranu.')}
              </span>
            </span>
          </label>
          <label className="flex items-start gap-2 cursor-pointer">
            <input
              type="radio"
              name="rdp-resolution-mode"
              checked={!rdpAutoResolution}
              onChange={() => setRdpAutoResolution(false)}
              className="mt-0.5 h-3.5 w-3.5 border-slate-700 bg-slate-800 text-cyan-500 focus:ring-0"
            />
            <span className="text-xs text-slate-300">
              {t('Stała rozdzielczość')}
              <span className="block text-[10px] text-slate-500">
                {t('Pulpit ma podany rozmiar, a obraz jest skalowany do okna. Inną rozdzielczość można wybrać w pasku sesji.')}
              </span>
            </span>
          </label>
        </div>

        <div className={`grid grid-cols-2 gap-4 ${rdpAutoResolution ? 'opacity-50' : ''}`}>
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
              disabled={rdpAutoResolution}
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
              disabled={rdpAutoResolution}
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

        <div className="space-y-3 rounded-lg border border-slate-800 bg-slate-900/40 p-3">
          <label className="flex items-start gap-2 cursor-pointer">
            <input
              type="checkbox"
              checked={gwEnabled}
              onChange={(e) => setGwEnabled(e.target.checked)}
              className="mt-0.5 h-4 w-4 rounded border-slate-700 bg-slate-800 text-cyan-500 focus:ring-0"
            />
            <span className="text-xs text-slate-300">
              {t('Połącz przez bramę RD (Remote Desktop Gateway)')}
              <span className="block text-[10px] text-slate-500">
                {t('Dla serwerów dostępnych tylko przez bramę usług pulpitu zdalnego. Sesja otwiera się w kliencie systemowym (Windows: mstsc, Linux: FreeRDP) – wbudowany klient nie obsługuje bram RD.')}
              </span>
            </span>
          </label>

          {gwEnabled && (
            <div className="space-y-3 pl-6">
              <div>
                <label htmlFor="rdp-gateway-host" className="block text-xs font-semibold text-slate-300">
                  {t('Adres bramy')}
                </label>
                <input
                  id="rdp-gateway-host"
                  type="text"
                  value={gwHost}
                  onChange={(e) => setGwHost(e.target.value)}
                  placeholder={t('np. brama.firma.pl lub brama.firma.pl:443')}
                  className={inputClass}
                  autoComplete="off"
                  spellCheck={false}
                />
              </div>

              <div className="space-y-1.5">
                <label className="flex items-center gap-2 cursor-pointer">
                  <input
                    type="radio"
                    name="rdp-gateway-credentials"
                    checked={gwSameCredentials}
                    onChange={() => setGwSameCredentials(true)}
                    className="h-3.5 w-3.5 border-slate-700 bg-slate-800 text-cyan-500 focus:ring-0"
                  />
                  <span className="text-xs text-slate-300">{t('Te same poświadczenia co do serwera RDP')}</span>
                </label>
                <label className="flex items-center gap-2 cursor-pointer">
                  <input
                    type="radio"
                    name="rdp-gateway-credentials"
                    checked={!gwSameCredentials}
                    onChange={() => setGwSameCredentials(false)}
                    className="h-3.5 w-3.5 border-slate-700 bg-slate-800 text-cyan-500 focus:ring-0"
                  />
                  <span className="text-xs text-slate-300">{t('Osobne poświadczenia bramy')}</span>
                </label>
              </div>

              {!gwSameCredentials && (
                <div className="grid grid-cols-2 gap-3">
                  <div>
                    <label htmlFor="rdp-gateway-user" className="block text-xs font-semibold text-slate-300">
                      {t('Użytkownik bramy')}
                    </label>
                    <input
                      id="rdp-gateway-user"
                      type="text"
                      value={gwUsername}
                      onChange={(e) => setGwUsername(e.target.value)}
                      placeholder={t('np. jan lub FIRMA\\jan')}
                      className={inputClass}
                      autoComplete="off"
                      spellCheck={false}
                    />
                  </div>
                  <div>
                    <label htmlFor="rdp-gateway-domain" className="block text-xs font-semibold text-slate-300">
                      {t('Domena bramy (opcjonalnie)')}
                    </label>
                    <input
                      id="rdp-gateway-domain"
                      type="text"
                      value={gwDomain}
                      onChange={(e) => setGwDomain(e.target.value)}
                      className={inputClass}
                      autoComplete="off"
                      spellCheck={false}
                    />
                  </div>
                  <div className="col-span-2">
                    <label htmlFor="rdp-gateway-password" className="block text-xs font-semibold text-slate-300">
                      {t('Hasło bramy')}
                    </label>
                    <input
                      id="rdp-gateway-password"
                      type="password"
                      value={gwPassword}
                      onChange={(e) => setGwPassword(e.target.value)}
                      placeholder={savedGatewayPassword ? t('Zapisane – wpisz nowe, aby zmienić') : ''}
                      className={inputClass}
                      autoComplete="new-password"
                    />
                    <span className="mt-1 block text-[10px] text-slate-500">
                      {t('Zapisywane zaszyfrowane w sejfie. Używa go FreeRDP; mstsc w Windows pyta o poświadczenia bramy sam.')}
                    </span>
                  </div>
                </div>
              )}

              {f.jumpHostId && (
                <p className="text-[10px] text-amber-300">
                  {t('Serwer pośredniczący SSH nie jest używany, gdy połączenie idzie przez bramę RD.')}
                </p>
              )}
            </div>
          )}
        </div>
      </div>
  );
};
