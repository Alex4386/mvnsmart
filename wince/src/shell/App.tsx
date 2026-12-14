/** The shell: menu bar, the device screen, the side panels (files, log, GPS, settings, stats) and dialogs. */
import { Archive, FolderOpen, Globe, HardDriveUpload } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { Button } from '@/components/ui/button';
import { Toaster } from '@/components/ui/sonner';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { TooltipProvider } from '@/components/ui/tooltip';
import { cn } from '@/lib/utils';
import { CE_ROOT, USER_ACTIVATION_EVENTS } from './constants';
import type { ShellController } from './controller';
import { canPickFolder } from './mount';
import { splitCommandLine } from './mount-paths';
import { ExitDialog, PromptDialog } from './ui/Dialogs';
import { FilesPanel } from './ui/FilesPanel';
import { GpsPanel } from './ui/GpsPanel';
import { useShell } from './ui/hooks';
import { LogPanel } from './ui/LogPanel';
import { FULLSCREEN_SHORTCUT, MenuBar, PANELS, type PanelTab } from './ui/MenuBar';
import { ProfilesDialog, SaveProfileDialog } from './ui/ProfileDialogs';
import { PasteProfileDialog } from './ui/PasteProfileDialog';
import { SettingsPanel } from './ui/SettingsPanel';
import { Stage } from './ui/Stage';
import { StatsPanel } from './ui/StatsPanel';
import { useFullscreen } from './ui/use-fullscreen';
import { ARCHIVE_ACCEPT, useMount, type FoundProfile } from './ui/use-mount';
import { PROFILE_ACCEPT, useProfiles } from './ui/use-profiles';

type Prompt = { kind: 'run' } | { kind: 'args'; exe: string } | { kind: 'url' } | null;

function isHttpUrl(text: string): boolean {
  try {
    const u = new URL(text.trim(), location.href);
    return u.protocol === 'http:' || u.protocol === 'https:';
  } catch {
    return false;
  }
}

/** `ctrl` lives as long as the page: the canvas can be transferred to its worker only once. */
export function App({ ctrl }: { ctrl: ShellController }) {
  const state = useShell(ctrl);
  // useMount reports profiles found in mounts; useProfiles (which needs useMount) handles them.
  const found = useRef<(f: FoundProfile) => void>(() => {});
  const mount = useMount(
    ctrl,
    useCallback((f: FoundProfile) => found.current(f), []),
  );
  const profiles = useProfiles(ctrl, mount);
  found.current = profiles.onFound;
  const fullscreen = useFullscreen();
  const [tab, setTab] = useState<PanelTab>('files');
  const [panelsOpen, setPanelsOpen] = useState(true);
  const [path, setPath] = useState(CE_ROOT);
  const [prompt, setPrompt] = useState<Prompt>(null);
  const [saveMode, setSaveMode] = useState<'save' | 'export' | null>(null);
  const [manageOpen, setManageOpen] = useState(false);
  const [pasteOpen, setPasteOpen] = useState(false);
  const immersive = fullscreen.active;

  // A fresh mount is where the user wants to look next.
  const lastMount = state.mounts.at(-1)?.cePath;
  // A user gesture anywhere: lets the GPS source ask for location access and (re)starts audio, which Safari allows
  // only in a gesture, also after the page was in the background. Touch activates on the release, not the press.
  useEffect(() => {
    const onGesture = () => {
      ctrl.gps.userGesture();
      ctrl.audio.unlock();
    };
    const onVisible = () => {
      if (document.visibilityState === 'visible') ctrl.audio.wake();
    };
    for (const t of USER_ACTIVATION_EVENTS) window.addEventListener(t, onGesture, true);
    document.addEventListener('visibilitychange', onVisible);
    return () => {
      for (const t of USER_ACTIVATION_EVENTS) window.removeEventListener(t, onGesture, true);
      document.removeEventListener('visibilitychange', onVisible);
    };
  }, [ctrl]);

  useEffect(() => {
    if (lastMount) setPath(lastMount);
  }, [lastMount]);

  // Full screen on F11 (instead of the browser's own, which hides nothing of the page).
  const { toggle } = fullscreen;
  const screenSize = state.screen;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== FULLSCREEN_SHORTCUT || e.repeat) return;
      e.preventDefault();
      e.stopPropagation();
      toggle(screenSize);
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [toggle, screenSize]);

  const showPanel = (t: PanelTab) => {
    setTab(t);
    setPanelsOpen(true);
  };

  return (
    <TooltipProvider>
      <div className="flex h-dvh flex-col">
        <div className={cn(immersive && 'hidden')}>
          <MenuBar
            ctrl={ctrl}
            mount={mount}
            profiles={profiles}
            fullscreen={fullscreen}
            panelsOpen={panelsOpen}
            onPanelsOpen={setPanelsOpen}
            onPanel={showPanel}
            onPrompt={(kind) => setPrompt({ kind })}
            onSaveProfile={setSaveMode}
            onManageProfiles={() => setManageOpen(true)}
            onPasteProfile={() => setPasteOpen(true)}
          />
        </div>

        {state.phase === 'error' && (
          <div role="alert" className="border-b bg-destructive/10 px-3 py-2 text-sm text-destructive">
            The emulator could not start: {state.initError}
          </div>
        )}

        <main className="flex min-h-0 flex-1 flex-col overflow-auto lg:flex-row lg:overflow-hidden">
          <Stage
            ctrl={ctrl}
            immersive={immersive}
            onExitImmersive={fullscreen.exit}
            expand={!panelsOpen}
            emptyActions={
              <div className="flex flex-wrap justify-center gap-2">
                {canPickFolder() && (
                  <Button size="sm" variant="secondary" disabled={mount.busy} onClick={mount.pickFolder}>
                    <FolderOpen />
                    Folder
                  </Button>
                )}
                <Button size="sm" variant="secondary" disabled={mount.busy} onClick={mount.pickArchive}>
                  <Archive />
                  Archive
                </Button>
                <Button size="sm" variant="secondary" disabled={mount.busy} onClick={() => setPrompt({ kind: 'url' })}>
                  <Globe />
                  URL
                </Button>
              </div>
            }
          />
          <aside
            aria-label="Panels"
            className={cn(
              'flex min-h-[420px] flex-1 flex-col border-t lg:flex-none lg:min-h-0 lg:w-[440px] lg:border-t-0 lg:border-l',
              (immersive || !panelsOpen) && 'hidden',
            )}
          >
            <Tabs value={tab} onValueChange={(v) => setTab(v as PanelTab)} className="flex min-h-0 flex-1 flex-col gap-0">
              <TabsList variant="line" className="w-full justify-start border-b px-2">
                {PANELS.map(({ id, label, icon: Icon }) => (
                  <TabsTrigger key={id} value={id}>
                    <Icon />
                    {label}
                  </TabsTrigger>
                ))}
              </TabsList>
              <TabsContent value="files" className="min-h-0 flex-1 p-3">
                <FilesPanel
                  ctrl={ctrl}
                  path={path}
                  onPath={setPath}
                  onRunWithArgs={(exe) => setPrompt({ kind: 'args', exe })}
                  onRunCommand={() => setPrompt({ kind: 'run' })}
                />
              </TabsContent>
              <TabsContent value="log" className="min-h-0 flex-1 p-3">
                <LogPanel store={ctrl.logs} />
              </TabsContent>
              <TabsContent value="gps" className="min-h-0 flex-1 overflow-auto p-3">
                <GpsPanel ctrl={ctrl} />
              </TabsContent>
              <TabsContent value="settings" className="min-h-0 flex-1 overflow-auto p-3">
                <SettingsPanel ctrl={ctrl} />
              </TabsContent>
              <TabsContent value="stats" className="min-h-0 flex-1 overflow-auto p-3">
                <StatsPanel ctrl={ctrl} />
              </TabsContent>
            </Tabs>
          </aside>
        </main>
      </div>

      <input
        ref={mount.folderInput}
        type="file"
        className="hidden"
        aria-hidden="true"
        tabIndex={-1}
        // React passes unknown lowercase attributes through as-is; "" turns it on.
        {...{ webkitdirectory: '' }}
        multiple
        onChange={(e) => {
          mount.onFolderInput(e.target.files);
          e.target.value = '';
        }}
      />
      <input
        ref={mount.archiveInput}
        type="file"
        className="hidden"
        aria-hidden="true"
        tabIndex={-1}
        accept={ARCHIVE_ACCEPT}
        multiple
        onChange={(e) => {
          mount.onArchiveInput(e.target.files);
          e.target.value = '';
        }}
      />

      <PromptDialog
        open={prompt?.kind === 'run'}
        title="Run"
        description="Type the path of a program and its arguments."
        label="Command line"
        initial={state.mounts[0] ? `"${state.mounts[0].cePath}\\"` : ''}
        okLabel="Run"
        validate={(t) => (splitCommandLine(t).exe ? null : 'Enter a program path')}
        onOk={(t) => {
          const { exe, args } = splitCommandLine(t);
          ctrl.run(exe, args);
        }}
        onOpenChange={(o) => !o && setPrompt(null)}
      />
      <PromptDialog
        open={prompt?.kind === 'args'}
        title="Run with arguments"
        description={<span className="font-mono">{prompt?.kind === 'args' ? prompt.exe : ''}</span>}
        label="Arguments"
        initial=""
        okLabel="Run"
        onOk={(t) => prompt?.kind === 'args' && ctrl.run(prompt.exe, t)}
        onOpenChange={(o) => !o && setPrompt(null)}
      />
      <PromptDialog
        open={prompt?.kind === 'url'}
        title="Mount an archive from a URL"
        description="A zip is read on demand with HTTP range requests; a 7z is downloaded first. The server must allow CORS."
        label="URL"
        placeholder="https://example.com/storage.zip"
        initial=""
        okLabel="Mount"
        validate={(t) => (isHttpUrl(t) ? null : 'Enter an http(s) URL')}
        onOk={(t) => mount.mountUrl(new URL(t.trim(), location.href).href)}
        onOpenChange={(o) => !o && setPrompt(null)}
      />
      <input
        ref={profiles.importInput}
        type="file"
        className="hidden"
        aria-hidden="true"
        tabIndex={-1}
        accept={PROFILE_ACCEPT}
        multiple
        onChange={(e) => {
          profiles.onImportInput(e.target.files);
          e.target.value = '';
        }}
      />
      <SaveProfileDialog ctrl={ctrl} mode={saveMode} profiles={profiles} onOpenChange={(o) => !o && setSaveMode(null)} />
      <ProfilesDialog ctrl={ctrl} open={manageOpen} profiles={profiles} onOpenChange={setManageOpen} onPaste={() => setPasteOpen(true)} />
      <PasteProfileDialog open={pasteOpen} profiles={profiles} onOpenChange={setPasteOpen} />
      <ExitDialog report={state.lastExit} onClose={() => ctrl.dismissExit()} />

      {mount.dragging && (
        <div className="pointer-events-none fixed inset-0 z-50 flex items-center justify-center bg-background/80 backdrop-blur-sm" aria-hidden="true">
          <div className="flex flex-col items-center gap-2 rounded-xl border-2 border-dashed px-10 py-8 text-center">
            <HardDriveUpload className="size-8 text-muted-foreground" />
            <p className="text-sm font-medium">Drop a folder or a zip/7z archive</p>
            <p className="text-xs text-muted-foreground">It is mounted at the next storage card</p>
          </div>
        </div>
      )}
      <Toaster position="bottom-right" />
    </TooltipProvider>
  );
}
