/** The top bar: Storage / Run / Profile / View menus, status badges, Stop and full screen. */
import {
  Activity,
  BookmarkPlus,
  Cpu,
  Download,
  Eject,
  FileArchive,
  FileUp,
  FolderOpen,
  FolderTree,
  Globe,
  HardDriveUpload,
  Library,
  MapPin,
  Maximize,
  Minimize,
  PanelRight,
  Play,
  ScrollText,
  Settings,
  Square,
  SquareTerminal,
  UserRoundX,
  ClipboardPaste,
} from 'lucide-react';
import { Badge } from '@/components/reui/badge';
import { Button } from '@/components/ui/button';
import {
  Menubar,
  MenubarCheckboxItem,
  MenubarContent,
  MenubarItem,
  MenubarLabel,
  MenubarMenu,
  MenubarRadioGroup,
  MenubarRadioItem,
  MenubarSeparator,
  MenubarShortcut,
  MenubarSub,
  MenubarSubContent,
  MenubarSubTrigger,
  MenubarTrigger,
} from '@/components/ui/menubar';
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip';
import { ZOOM_LABELS, ZOOM_OPTIONS, type ZoomOption } from '../constants';
import type { ShellController, ShellState } from '../controller';
import { canPickFolder } from '../mount';
import { gpsBadge } from './GpsPanel';
import { useGpsStatus, useShell } from './hooks';
import type { Fullscreen } from './use-fullscreen';
import type { MountActions } from './use-mount';
import type { ProfileActions } from './use-profiles';

export type PanelTab = 'files' | 'log' | 'gps' | 'settings' | 'stats';

export const PANELS: ReadonlyArray<{ id: PanelTab; label: string; icon: typeof FolderTree }> = [
  { id: 'files', label: 'Files', icon: FolderTree },
  { id: 'log', label: 'Log', icon: ScrollText },
  { id: 'gps', label: 'GPS', icon: MapPin },
  { id: 'settings', label: 'Settings', icon: Settings },
  { id: 'stats', label: 'Stats', icon: Activity },
];

/** Keyboard shortcut for full screen (keys go to the guest only while its screen has focus). */
export const FULLSCREEN_SHORTCUT = 'F11';

interface Props {
  ctrl: ShellController;
  mount: MountActions;
  profiles: ProfileActions;
  fullscreen: Fullscreen;
  panelsOpen: boolean;
  onPanelsOpen: (open: boolean) => void;
  onPanel: (tab: PanelTab) => void;
  onPrompt: (kind: 'run' | 'url') => void;
  onSaveProfile: (mode: 'save' | 'export') => void;
  onManageProfiles: () => void;
  onPasteProfile: () => void;
}

function PhaseBadge({ s }: { s: ShellState }) {
  switch (s.phase) {
    case 'starting':
      return <Badge variant="info-light">starting</Badge>;
    case 'error':
      return <Badge variant="destructive-light">unavailable</Badge>;
    case 'running':
      return <Badge variant="success-light">running</Badge>;
    default:
      return <Badge variant="secondary">idle</Badge>;
  }
}

export function MenuBar(p: Props) {
  const { ctrl, mount, profiles, fullscreen } = p;
  const state = useShell(ctrl);
  const gps = gpsBadge(useGpsStatus(ctrl));
  const running = state.phase === 'running';
  const ready = state.phase === 'ready';
  const active = state.profile;
  const autorun = active?.autorun;
  const folder = canPickFolder();

  return (
    <header className="flex h-10 shrink-0 items-center gap-1 border-b bg-background px-2">
      <div className="flex items-center gap-1.5 px-1.5">
        <Cpu className="size-4 text-muted-foreground" />
        <span className="text-sm font-semibold tracking-tight">wince</span>
      </div>
      <Menubar className="h-7 border-none p-0 shadow-none">
        <MenubarMenu>
          <MenubarTrigger>Storage</MenubarTrigger>
          <MenubarContent className="w-64">
            <MenubarLabel className="text-xs font-normal text-muted-foreground">
              {active?.pending.length ? `Next mount goes to ${active.pending[0]}` : 'Mount as a storage card'}
            </MenubarLabel>
            <MenubarItem disabled={!folder || mount.busy} onSelect={mount.pickFolder}>
              <FolderOpen /> Folder…
            </MenubarItem>
            <MenubarItem disabled={mount.busy} onSelect={mount.pickArchive}>
              <FileArchive /> Archive file (zip, 7z)…
            </MenubarItem>
            <MenubarItem disabled={mount.busy} onSelect={() => p.onPrompt('url')}>
              <Globe /> Archive from URL…
            </MenubarItem>
            <MenubarSeparator />
            <MenubarSub>
              <MenubarSubTrigger disabled={!state.mounts.length || running} className="data-disabled:pointer-events-none data-disabled:opacity-50">
                <Eject /> Unmount
              </MenubarSubTrigger>
              <MenubarSubContent className="w-64">
                {state.mounts.map((m) => (
                  <MenubarItem key={m.cePath} onSelect={() => ctrl.unmount(m.cePath)}>
                    <span className="font-mono text-xs">{m.cePath}</span>
                    <span className="ml-auto max-w-32 truncate text-xs text-muted-foreground">{m.name}</span>
                  </MenubarItem>
                ))}
              </MenubarSubContent>
            </MenubarSub>
            {!folder && (
              <MenubarLabel className="text-xs font-normal text-muted-foreground">Folders cannot be picked here; use an archive.</MenubarLabel>
            )}
          </MenubarContent>
        </MenubarMenu>

        <MenubarMenu>
          <MenubarTrigger>Run</MenubarTrigger>
          <MenubarContent className="w-64">
            <MenubarItem disabled={!ready} onSelect={() => p.onPrompt('run')}>
              <SquareTerminal /> Run…
            </MenubarItem>
            <MenubarItem disabled={!ready || !autorun} onSelect={() => ctrl.runAutorun()}>
              <Play />
              <span className="min-w-0 truncate">{autorun ? `Start ${autorun.exe.split('\\').pop()}` : 'Start profile program'}</span>
            </MenubarItem>
            <MenubarSeparator />
            <MenubarItem variant="destructive" disabled={!running} onSelect={() => ctrl.stop()}>
              <Square /> Stop
            </MenubarItem>
          </MenubarContent>
        </MenubarMenu>

        <MenubarMenu>
          <MenubarTrigger>Profile</MenubarTrigger>
          <MenubarContent className="w-64">
            {active && (
              <>
                <MenubarLabel className="truncate text-xs font-normal text-muted-foreground">Active: {active.name}</MenubarLabel>
                <MenubarSeparator />
              </>
            )}
            <MenubarSub>
              <MenubarSubTrigger disabled={!state.profiles.length} className="data-disabled:pointer-events-none data-disabled:opacity-50">
                <Play /> Apply
              </MenubarSubTrigger>
              <MenubarSubContent className="w-56">
                {state.profiles.map((s) => (
                  <MenubarItem key={s.id} onSelect={() => profiles.applySaved(s)}>
                    <span className="min-w-0 truncate">{s.name}</span>
                    {active?.id === s.id && <MenubarShortcut>active</MenubarShortcut>}
                  </MenubarItem>
                ))}
              </MenubarSubContent>
            </MenubarSub>
            <MenubarItem onSelect={() => p.onSaveProfile('save')}>
              <BookmarkPlus /> Save current as…
            </MenubarItem>
            <MenubarItem onSelect={p.onManageProfiles}>
              <Library /> Manage profiles…
            </MenubarItem>
            <MenubarSeparator />
            <MenubarItem onSelect={profiles.pickImport}>
              <FileUp /> Import from file…
            </MenubarItem>
            <MenubarItem onSelect={p.onPasteProfile}>
              <ClipboardPaste /> Import from text or link…
            </MenubarItem>
            <MenubarItem onSelect={() => p.onSaveProfile('export')}>
              <Download /> Export current…
            </MenubarItem>
            {active && (
              <>
                <MenubarSeparator />
                <MenubarItem onSelect={() => ctrl.clearProfile()}>
                  <UserRoundX /> Detach profile
                </MenubarItem>
              </>
            )}
          </MenubarContent>
        </MenubarMenu>

        <MenubarMenu>
          <MenubarTrigger>View</MenubarTrigger>
          <MenubarContent className="w-56">
            <MenubarLabel className="text-xs font-normal text-muted-foreground">Zoom</MenubarLabel>
            <MenubarRadioGroup value={state.settings.zoom} onValueChange={(v) => ctrl.updateSettings({ zoom: v as ZoomOption })}>
              {ZOOM_OPTIONS.map((z) => (
                <MenubarRadioItem key={z} value={z}>
                  {ZOOM_LABELS[z] ?? `${z}×`}
                </MenubarRadioItem>
              ))}
            </MenubarRadioGroup>
            <MenubarSeparator />
            <MenubarItem onSelect={() => fullscreen.toggle(state.screen)}>
              {fullscreen.active ? <Minimize /> : <Maximize />} {fullscreen.active ? 'Exit full screen' : 'Full screen'}
              <MenubarShortcut>{FULLSCREEN_SHORTCUT}</MenubarShortcut>
            </MenubarItem>
            <MenubarCheckboxItem checked={p.panelsOpen} onCheckedChange={(v) => p.onPanelsOpen(v === true)}>
              Side panel
            </MenubarCheckboxItem>
            <MenubarSeparator />
            {PANELS.map(({ id, label, icon: Icon }) => (
              <MenubarItem key={id} onSelect={() => p.onPanel(id)}>
                <Icon /> {label}
              </MenubarItem>
            ))}
          </MenubarContent>
        </MenubarMenu>
      </Menubar>

      <span className="flex-1" />
      <PhaseBadge s={state} />
      <Badge variant={gps.variant} className="hidden sm:inline-flex">
        {gps.text}
      </Badge>
      {active && (
        <Badge variant="outline" className="hidden max-w-40 truncate md:inline-flex" title={`Profile: ${active.name}`}>
          {active.name}
          {active.pending.length ? ` · ${active.pending.length} to mount` : ''}
        </Badge>
      )}
      {running && (
        <span className="hidden max-w-56 truncate font-mono text-xs text-muted-foreground lg:inline" title={state.running ?? ''}>
          {state.running}
        </span>
      )}
      {mount.busy && <HardDriveUpload className="size-4 animate-pulse text-muted-foreground" aria-label="Mounting" />}
      <Button variant="destructive" size="sm" disabled={!running} onClick={() => ctrl.stop()}>
        <Square />
        <span className="hidden sm:inline">Stop</span>
      </Button>
      <Tooltip>
        <TooltipTrigger asChild>
          <Button variant="ghost" size="icon-sm" aria-label="Full screen" onClick={() => fullscreen.toggle(state.screen)}>
            <Maximize />
          </Button>
        </TooltipTrigger>
        <TooltipContent>Full screen ({FULLSCREEN_SHORTCUT})</TooltipContent>
      </Tooltip>
      <Tooltip>
        <TooltipTrigger asChild>
          <Button
            variant={p.panelsOpen ? 'secondary' : 'ghost'}
            size="icon-sm"
            aria-label="Side panel"
            aria-pressed={p.panelsOpen}
            onClick={() => p.onPanelsOpen(!p.panelsOpen)}
          >
            <PanelRight />
          </Button>
        </TooltipTrigger>
        <TooltipContent>Side panel</TooltipContent>
      </Tooltip>
    </header>
  );
}
