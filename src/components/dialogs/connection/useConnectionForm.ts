import { useState, useEffect, useMemo } from 'react';
import { jumpChain, jumpHostCandidates } from '../../../utils/jumpHosts';
import { api } from '../../../services/api';
import { Connection, Credential, Group, PortForwardRule, ProtocolType, SshAuthType, ForwardType } from '../../../types';
import { useT } from '../../../i18n';
import { isValidPort, isValidRdpSize, MAX_PORT, MAX_RDP_SIZE, MIN_RDP_SIZE } from '../../../utils/numberInput';

export interface ConnectionModalProps {
  isOpen: boolean;
  onClose: () => void;
  onSave: (connection: Connection, rawPassword?: string, rawKey?: string, rawPassphrase?: string, rawGatewayPassword?: string) => Promise<void>;
  editingConnection: Connection | null;
  groups: Group[];
  credentials: Credential[];
  defaultGroupId: string | null;
  /** Creates a new folder/group directly from the connection form. */
  onCreateGroup?: (group: Group) => Promise<Group>;
  /** New connection pre-filled from a quick connection ("Save in the vault" on its tab). */
  draft?: Partial<Connection> | null;
  /** Saved connections – the jump host choice. */
  connections?: Connection[];
}

/** State and actions of the connection form (ConnectionModal and its tabs). */
/** RD Gateway address: host name or IP address, optionally ":port" (the backend checks it again). */
export function isValidGatewayAddress(raw: string): boolean {
  const s = raw.trim();
  const m = /^(?:\[([0-9a-fA-F:.]+)\]|([A-Za-z0-9_][A-Za-z0-9._-]*)|([0-9a-fA-F:]+:[0-9a-fA-F:.]*))(?::(\d{1,5}))?$/.exec(s);
  if (!m) return false;
  if (m[3] && m[4]) return false; // bare IPv6 with a port is ambiguous
  const port = m[4] ? Number(m[4]) : 443;
  return port >= 1 && port <= 65535 && s.length <= 260;
}

export function useConnectionForm({
  isOpen,
  onClose,
  onSave,
  editingConnection,
  groups,
  credentials,
  defaultGroupId,
  onCreateGroup,
  draft,
  connections = [],
}: ConnectionModalProps) {
  const t = useT();
  const [activeTab, setActiveTab] = useState<'general' | 'auth' | 'tunnels' | 'rdp' | 'notes'>('general');

  // Form states
  const [name, setName] = useState('');
  const [groupId, setGroupId] = useState<string | null>(null);
  // Inline "new group" form
  const [isAddingGroup, setIsAddingGroup] = useState(false);
  const [newGroupName, setNewGroupName] = useState('');
  const [newGroupParentId, setNewGroupParentId] = useState<string | null>(null);
  const [creatingGroup, setCreatingGroup] = useState(false);
  const [groupError, setGroupError] = useState<string | null>(null);
  const [credentialId, setCredentialId] = useState<string | null>(null);
  const [protocol, setProtocol] = useState<ProtocolType>('ssh');
  const [host, setHost] = useState('');
  const [port, setPort] = useState<number>(22);
  const [jumpHostId, setJumpHostId] = useState<string>('');
  const [username, setUsername] = useState('');

  // Password & credentials
  const [password, setPassword] = useState('');
  const [showPassword, setShowPassword] = useState(false);
  const [revealingPassword, setRevealingPassword] = useState(false);

  const [sshAuthType, setSshAuthType] = useState<SshAuthType>('password');
  const [privateKey, setPrivateKey] = useState('');
  const [passphrase, setPassphrase] = useState('');
  const [certificateContent, setCertificateContent] = useState('');
  const [keyInputMode, setKeyInputMode] = useState<'file' | 'text'>('file');
  const [keyFilePath, setKeyFilePath] = useState('');
  const [promptKeyPassphrase, setPromptKeyPassphrase] = useState(false);
  const [certInputMode, setCertInputMode] = useState<'file' | 'text'>('file');
  const [certFilePath, setCertFilePath] = useState('');

  // Port forwarding
  const [portForwarding, setPortForwarding] = useState<PortForwardRule[]>([]);

  // RDP settings
  const [rdpWidth, setRdpWidth] = useState(1920);
  const [rdpHeight, setRdpHeight] = useState(1080);
  const [rdpDomain, setRdpDomain] = useState('');
  const [rdpSound, setRdpSound] = useState(false);
  const [rdpClipboard, setRdpClipboard] = useState(true);
  const [rdpLegacyGraphics, setRdpLegacyGraphics] = useState(false);
  /** true: the desktop fits the window (Auto); false: fixed rdpWidth × rdpHeight */
  const [rdpAutoResolution, setRdpAutoResolution] = useState(true);
  // RD Gateway
  const [gwEnabled, setGwEnabled] = useState(false);
  const [gwHost, setGwHost] = useState('');
  const [gwSameCredentials, setGwSameCredentials] = useState(true);
  const [gwUsername, setGwUsername] = useState('');
  const [gwDomain, setGwDomain] = useState('');
  /** New gateway password typed in the form ('' = keep the saved one) */
  const [gwPassword, setGwPassword] = useState('');

  // Tags & notes
  const [tagsInput, setTagsInput] = useState('');
  const [notes, setNotes] = useState('');
  const [defaultDownloadDir, setDefaultDownloadDir] = useState(''); // RDP exchange folder
  const [sftpLocalDir, setSftpLocalDir] = useState('');
  const [sftpRemoteDir, setSftpRemoteDir] = useState('');

  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (editingConnection) {
      setName(editingConnection.name);
      setGroupId(editingConnection.groupId);
      setCredentialId(editingConnection.credentialId || null);
      setProtocol(editingConnection.protocol);
      setHost(editingConnection.host);
      setPort(editingConnection.port);
      setJumpHostId(editingConnection.jumpHostId || '');
      setUsername(editingConnection.username);
      setSshAuthType(editingConnection.sshAuthType);
      setPassword(''); // keep blank unless user types new one or reveals
      setShowPassword(false);
      setPrivateKey('');
      setPassphrase('');
      setKeyFilePath(editingConnection.keyFilePath || '');
      setPromptKeyPassphrase(Boolean(editingConnection.promptKeyPassphrase));
      // A saved key text opens as text; otherwise (no key yet, or a file) the file choice
      setKeyInputMode(editingConnection.keyFilePath || !editingConnection.privateKeyEncrypted ? 'file' : 'text');
      setCertificateContent(editingConnection.certificateContent || '');
      setCertFilePath(editingConnection.certificateFilePath || '');
      setCertInputMode(editingConnection.certificateFilePath || !editingConnection.certificateContent ? 'file' : 'text');
      setPortForwarding(editingConnection.portForwarding || []);
      if (editingConnection.rdpSettings) {
        setRdpWidth(editingConnection.rdpSettings.width);
        setRdpHeight(editingConnection.rdpSettings.height);
        setRdpDomain(editingConnection.rdpSettings.domain || '');
        setRdpSound(editingConnection.rdpSettings.sound);
        setRdpClipboard(editingConnection.rdpSettings.clipboard);
        setRdpLegacyGraphics(!!editingConnection.rdpSettings.legacyGraphics);
      }
      setRdpAutoResolution(editingConnection.rdpSettings?.autoResolution !== false);
      const gw = editingConnection.rdpSettings?.gateway;
      setGwEnabled(!!gw?.enabled);
      setGwHost(gw?.host || '');
      setGwSameCredentials(gw?.sameCredentials ?? true);
      setGwUsername(gw?.username || '');
      setGwDomain(gw?.domain || '');
      setGwPassword('');
      setTagsInput(editingConnection.tags.join(', '));
      setNotes(editingConnection.notes || '');
      const isSsh = editingConnection.protocol === 'ssh';
      setDefaultDownloadDir(isSsh ? '' : editingConnection.defaultDownloadDir || '');
      // Up to 1.1.3 the SFTP local start folder was kept in defaultDownloadDir
      setSftpLocalDir(editingConnection.sftpLocalDir || (isSsh ? editingConnection.defaultDownloadDir || '' : ''));
      setSftpRemoteDir(editingConnection.sftpRemoteDir || '');
    } else {
      // New connection defaults
      setName('');
      setGroupId(defaultGroupId);
      setCredentialId(null);
      setProtocol('ssh');
      setHost('');
      setPort(22);
      setJumpHostId('');
      setUsername('root');
      setPassword('');
      setShowPassword(false);
      setSshAuthType('password');
      setPrivateKey('');
      setPassphrase('');
      setKeyFilePath('');
      setPromptKeyPassphrase(false);
      setKeyInputMode('file');
      setCertificateContent('');
      setCertFilePath('');
      setCertInputMode('file');
      setPortForwarding([]);
      setRdpWidth(1920);
      setRdpHeight(1080);
      setRdpDomain('');
      setRdpSound(false);
      setRdpClipboard(true);
      setRdpLegacyGraphics(false);
      setRdpAutoResolution(true);
      setGwEnabled(false);
      setGwHost('');
      setGwSameCredentials(true);
      setGwUsername('');
      setGwDomain('');
      setGwPassword('');
      setTagsInput('');
      setNotes('');
      setDefaultDownloadDir('');
      setSftpLocalDir('');
      setSftpRemoteDir('');
      if (draft) {
        setName(draft.name ?? '');
        if (draft.protocol) setProtocol(draft.protocol);
        if (draft.host) setHost(draft.host);
        if (draft.port) setPort(draft.port);
        setUsername(draft.username ?? '');
        if (draft.sshAuthType) setSshAuthType(draft.sshAuthType);
      }
    }
    setActiveTab('general');
    setError(null);
    setIsAddingGroup(false);
    setGroupError(null);
  }, [editingConnection, defaultGroupId, isOpen, draft]);

  const selfId = editingConnection?.id ?? null;
  const jumpCandidates = useMemo(() => jumpHostCandidates(connections, selfId), [connections, selfId]);
  // "this computer → bastion2 → bastion1 → target" for the hint under the field
  const jumpPath = useMemo(() => {
    if (!jumpHostId) return '';
    const first = connections.find((c) => c.id === jumpHostId);
    if (!first) return '';
    const chain = [first, ...jumpChain(connections, first)].reverse();
    return [t('ten komputer'), ...chain.map((c) => c.name), name.trim() || host.trim() || t('cel')].join(' → ');
  }, [jumpHostId, connections, name, host, t]);

  const handleCreateGroup = async () => {
    if (!onCreateGroup) return;
    const trimmed = newGroupName.trim();
    if (!trimmed) {
      setGroupError(t('Podaj nazwę grupy'));
      return;
    }
    const duplicate = groups.some(
      (g) => g.name.trim().toLowerCase() === trimmed.toLowerCase() && (g.parentId || null) === newGroupParentId
    );
    if (duplicate) {
      setGroupError(t('Grupa o tej nazwie już istnieje w wybranym miejscu'));
      return;
    }
    setCreatingGroup(true);
    setGroupError(null);
    try {
      const created = await onCreateGroup({
        id: 'group-' + Math.random().toString(36).substring(2, 9),
        name: trimmed,
        parentId: newGroupParentId,
        icon: 'folder',
        color: '#3b82f6',
      });
      setGroupId(created.id);
      setIsAddingGroup(false);
      setNewGroupName('');
    } catch (err: unknown) {
      setGroupError(err instanceof Error ? err.message : String(err));
    } finally {
      setCreatingGroup(false);
    }
  };

  // Update default port when changing protocol
  const handleProtocolChange = (p: ProtocolType) => {
    setProtocol(p);
    if (!editingConnection) {
      setPort(p === 'ssh' ? 22 : 3389);
    }
  };

  // Reveal password via Master Password (Założenie 7)
  const handleRevealPassword = async () => {
    if (!editingConnection) {
      setShowPassword(!showPassword);
      return;
    }

    if (showPassword) {
      setShowPassword(false);
      return;
    }

    setRevealingPassword(true);
    try {
      const plaintext = await api.revealPassword(editingConnection.id);
      setPassword(plaintext);
      setShowPassword(true);
    } catch (err: unknown) {
      setError(t('Nie udało się odszyfrować hasła: ') + (err instanceof Error ? err.message : String(err)));
    } finally {
      setRevealingPassword(false);
    }
  };

  // Port forwarding rule management (Założenie 4)
  const addPortForwardRule = (forwardType: ForwardType) => {
    const newRule: PortForwardRule = {
      id: 'pf-' + Math.random().toString(36).substring(2, 9),
      forwardType,
      localPort: forwardType === 'dynamic' ? 1080 : 8080,
      remoteHost: forwardType === 'dynamic' ? undefined : '127.0.0.1',
      remotePort: forwardType === 'dynamic' ? undefined : 80,
      enabled: true,
    };
    setPortForwarding([...portForwarding, newRule]);
  };

  const removePortForwardRule = (id: string) => {
    setPortForwarding(portForwarding.filter(r => r.id !== id));
  };

  const updatePortForwardRule = (id: string, updates: Partial<PortForwardRule>) => {
    setPortForwarding(portForwarding.map(r => r.id === id ? { ...r, ...updates } : r));
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!name.trim()) {
      setError(t('Podaj nazwę połączenia'));
      setActiveTab('general');
      return;
    }
    if (!host.trim()) {
      setError(t('Podaj adres hosta'));
      setActiveTab('general');
      return;
    }
    if (!isValidPort(port)) {
      setError(t('Port musi być liczbą od 1 do {max}', { max: MAX_PORT }));
      setActiveTab('general');
      return;
    }
    if (protocol === 'ssh' && portForwarding.some((r) => !isValidPort(r.localPort) || (r.forwardType !== 'dynamic' && !isValidPort(r.remotePort ?? 80)))) {
      setError(t('Porty tuneli SSH muszą być liczbami od 1 do {max}', { max: MAX_PORT }));
      setActiveTab('tunnels');
      return;
    }
    if (protocol === 'rdp' && (!isValidRdpSize(rdpWidth) || !isValidRdpSize(rdpHeight))) {
      setError(t('Rozdzielczość RDP: szerokość i wysokość od {min} do {max} pikseli', { min: MIN_RDP_SIZE, max: MAX_RDP_SIZE }));
      setActiveTab('rdp');
      return;
    }

    if (protocol === 'rdp' && gwEnabled) {
      if (!isValidGatewayAddress(gwHost)) {
        setError(t('Podaj adres bramy RD: nazwę hosta lub adres IP, opcjonalnie z portem (np. brama.firma.pl:443).'));
        setActiveTab('rdp');
        return;
      }
      if (!gwSameCredentials && !gwUsername.trim()) {
        setError(t('Podaj użytkownika bramy RD albo wybierz te same poświadczenia co do RDP.'));
        setActiveTab('rdp');
        return;
      }
    }

    setSaving(true);
    setError(null);
    try {
      const conn: Connection = {
        id: editingConnection ? editingConnection.id : 'conn-' + Math.random().toString(36).substring(2, 9),
        name: name.trim(),
        groupId,
        credentialId: credentialId || undefined,
        protocol,
        host: host.trim(),
        port,
        username: username.trim(),
        passwordEncrypted: editingConnection ? editingConnection.passwordEncrypted : undefined,
        sshAuthType,
        privateKeyEncrypted: editingConnection ? editingConnection.privateKeyEncrypted : undefined,
        privateKeyPassphraseEncrypted: promptKeyPassphrase ? undefined : (editingConnection ? editingConnection.privateKeyPassphraseEncrypted : undefined),
        certificateContent: certificateContent.trim() || undefined,
        // The file (read at every connection) applies only when "file" is selected – otherwise a
        // pasted key/certificate would be silently replaced by an old file.
        certificateFilePath: (certInputMode === 'file' && certFilePath.trim()) || undefined,
        keyFilePath: (keyInputMode === 'file' && keyFilePath.trim()) || undefined,
        promptKeyPassphrase: Boolean(promptKeyPassphrase),
        jumpHostId: jumpHostId || undefined,
        portForwarding,
        rdpSettings: protocol === 'rdp' ? {
          width: rdpWidth,
          height: rdpHeight,
          colorDepth: 32,
          domain: rdpDomain.trim() || undefined,
          sound: rdpSound,
          clipboard: rdpClipboard,
          legacyGraphics: rdpLegacyGraphics || undefined,
          autoResolution: rdpAutoResolution ? undefined : false,
          // Kept while switched off too, so the settings are there when it is switched on again
          gateway: gwEnabled || gwHost.trim()
            ? {
                enabled: gwEnabled,
                host: gwHost.trim(),
                sameCredentials: gwSameCredentials,
                username: gwSameCredentials ? undefined : gwUsername.trim() || undefined,
                domain: gwSameCredentials ? undefined : gwDomain.trim() || undefined,
              }
            : undefined,
        } : undefined,
        rdpGatewayPasswordEncrypted: editingConnection ? editingConnection.rdpGatewayPasswordEncrypted : undefined,
        tags: tagsInput.split(',').map(t => t.trim()).filter(Boolean),
        notes: notes.trim() || undefined,
        defaultDownloadDir: protocol === 'rdp' ? defaultDownloadDir.trim() || undefined : undefined,
        sftpLocalDir: protocol === 'ssh' ? sftpLocalDir.trim() || undefined : undefined,
        sftpRemoteDir: protocol === 'ssh' ? sftpRemoteDir.trim() || undefined : undefined,
        createdAt: editingConnection ? editingConnection.createdAt : new Date().toISOString(),
        updatedAt: new Date().toISOString(),
      };

      await onSave(
        conn,
        password ? password : undefined,
        privateKey ? privateKey : undefined,
        promptKeyPassphrase ? '' : (passphrase ? passphrase : undefined),
        gwPassword ? gwPassword : undefined
      );

      onClose();
    } catch (err: unknown) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  };

  return {
    isOpen,
    onClose,
    onSave,
    editingConnection,
    groups,
    credentials,
    defaultGroupId,
    onCreateGroup,
    draft,
    connections,
    t,
    activeTab,
    setActiveTab,
    name,
    setName,
    groupId,
    setGroupId,
    isAddingGroup,
    setIsAddingGroup,
    newGroupName,
    setNewGroupName,
    newGroupParentId,
    setNewGroupParentId,
    creatingGroup,
    setCreatingGroup,
    groupError,
    setGroupError,
    credentialId,
    setCredentialId,
    protocol,
    setProtocol,
    host,
    setHost,
    port,
    setPort,
    jumpHostId,
    setJumpHostId,
    username,
    setUsername,
    password,
    setPassword,
    showPassword,
    setShowPassword,
    revealingPassword,
    setRevealingPassword,
    sshAuthType,
    setSshAuthType,
    privateKey,
    setPrivateKey,
    passphrase,
    setPassphrase,
    certificateContent,
    setCertificateContent,
    keyInputMode,
    setKeyInputMode,
    keyFilePath,
    setKeyFilePath,
    promptKeyPassphrase,
    setPromptKeyPassphrase,
    certInputMode,
    setCertInputMode,
    certFilePath,
    setCertFilePath,
    portForwarding,
    setPortForwarding,
    rdpWidth,
    setRdpWidth,
    rdpHeight,
    setRdpHeight,
    rdpDomain,
    setRdpDomain,
    rdpSound,
    setRdpSound,
    rdpClipboard,
    rdpLegacyGraphics,
    setRdpLegacyGraphics,
    rdpAutoResolution,
    setRdpAutoResolution,
    gwEnabled,
    setGwEnabled,
    gwHost,
    setGwHost,
    gwSameCredentials,
    setGwSameCredentials,
    gwUsername,
    setGwUsername,
    gwDomain,
    setGwDomain,
    gwPassword,
    setGwPassword,
    setRdpClipboard,
    tagsInput,
    setTagsInput,
    notes,
    setNotes,
    defaultDownloadDir,
    setDefaultDownloadDir,
    sftpLocalDir,
    setSftpLocalDir,
    sftpRemoteDir,
    setSftpRemoteDir,
    saving,
    setSaving,
    error,
    setError,
    selfId,
    jumpCandidates,
    jumpPath,
    handleCreateGroup,
    handleProtocolChange,
    handleRevealPassword,
    addPortForwardRule,
    removePortForwardRule,
    updatePortForwardRule,
    handleSubmit,
  };
}

export type ConnectionForm = ReturnType<typeof useConnectionForm>;
