/** Profile dialogs: save or export the current setup, and the list of saved profiles (apply, rename, export, delete). */
import { Check, ClipboardPaste, Download, FileUp, Pencil, Play, Trash2, Unlink, X } from 'lucide-react';
import { useEffect, useState } from 'react';
import { Badge } from '@/components/reui/badge';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from '@/components/ui/empty';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import type { ShellController } from '../controller';
import { pluginCount } from '../host-dlls';
import { type Autorun, type DeviceProfile, type ProfileMount, type SavedProfile, withoutUrl } from '../profiles';
import { useShell } from './hooks';
import type { ProfileActions } from './use-profiles';

/** One-line facts about a profile for lists and previews. */
export function profileFacts(p: DeviceProfile): string[] {
  const facts: string[] = [];
  if (p.screenWidth && p.screenHeight) facts.push(`${p.screenWidth}×${p.screenHeight}`);
  if (p.registrySeed?.length) facts.push(`${p.registrySeed.length} registry value${p.registrySeed.length === 1 ? '' : 's'}`);
  if (p.gpsOutputs?.length) facts.push(`GPS ${p.gpsOutputs.map((o) => `${o.device} ${o.protocol.toUpperCase()}`).join(', ')}`);
  if (p.gpsApi) facts.push('gpsapi.dll');
  if (p.script) facts.push('script');
  if (p.hostDlls?.length) {
    const n = pluginCount(p.hostDlls);
    facts.push(`${p.hostDlls.length} host DLL${p.hostDlls.length === 1 ? '' : 's'}${n ? ` (${n} with code)` : ''}`);
  }
  if (p.mounts?.length) facts.push(`${p.mounts.length} mount${p.mounts.length === 1 ? '' : 's'}`);
  return facts;
}

interface SaveProps {
  ctrl: ShellController;
  /** 'save' adds it to the saved list, 'export' downloads it. */
  mode: 'save' | 'export' | null;
  profiles: ProfileActions;
  onOpenChange: (open: boolean) => void;
}

/** Saves or exports the current setup: settings, mounts and an optional program to start. */
export function SaveProfileDialog({ ctrl, mode, profiles, onOpenChange }: SaveProps) {
  const state = useShell(ctrl);
  const [name, setName] = useState('');
  const [exe, setExe] = useState('');
  const [args, setArgs] = useState('');
  const open = mode !== null;

  useEffect(() => {
    if (!open) return;
    const s = ctrl.state;
    const a = s.profile?.autorun;
    setName(s.profile?.name ?? '');
    setExe(a?.exe ?? s.running ?? s.lastExit?.exe ?? '');
    setArgs(a?.args ?? '');
  }, [open, ctrl]);

  const autorun: Autorun | null = exe.trim() ? { exe: exe.trim(), args: args.trim() } : null;
  const preview = ctrl.currentProfile(name, autorun);
  const exists = mode === 'save' && state.profiles.some((p) => p.name.toLowerCase() === name.trim().toLowerCase());

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-lg">
        <form
          className="flex min-w-0 flex-col gap-4"
          onSubmit={(e) => {
            e.preventDefault();
            if (mode === 'save') {
              if (!name.trim()) return;
              ctrl.saveProfile(name, preview, true);
            } else {
              profiles.exportProfile(preview);
            }
            onOpenChange(false);
          }}
        >
          <DialogHeader>
            <DialogTitle>{mode === 'save' ? 'Save profile' : 'Export profile'}</DialogTitle>
            <DialogDescription>
              The screen, registry seed and GPS settings, the mounts (archive URLs are kept; folders are asked for when it is applied) and the program to start.
            </DialogDescription>
          </DialogHeader>
          <div className="flex flex-col gap-2">
            <Label htmlFor="profile-name">Name</Label>
            <Input id="profile-name" autoFocus value={name} required={mode === 'save'} placeholder="My device" onChange={(e) => setName(e.target.value)} />
            {exists && <p className="text-xs text-muted-foreground">Replaces the saved profile with this name.</p>}
          </div>
          <div className="grid grid-cols-[1fr_8rem] gap-2">
            <div className="flex flex-col gap-2">
              <Label htmlFor="profile-exe">Start program (optional)</Label>
              <Input id="profile-exe" className="font-mono text-xs" value={exe} placeholder="\Storage Card\App.exe" onChange={(e) => setExe(e.target.value)} />
            </div>
            <div className="flex flex-col gap-2">
              <Label htmlFor="profile-args">Arguments</Label>
              <Input id="profile-args" className="font-mono text-xs" value={args} onChange={(e) => setArgs(e.target.value)} />
            </div>
          </div>
          <div className="flex min-w-0 flex-col gap-1.5 rounded-lg border bg-muted/30 p-2.5 text-xs">
            <div className="flex flex-wrap gap-1">
              {profileFacts(preview).map((f) => (
                <Badge key={f} variant="secondary">
                  {f}
                </Badge>
              ))}
            </div>
            {preview.mounts?.map((m) => (
              <div key={m.cePath} className="flex min-w-0 gap-2 font-mono">
                <span className="shrink-0">{m.cePath}</span>
                <span className="truncate text-muted-foreground">{m.url ?? m.hostDir ?? '(asked for)'}</span>
              </div>
            ))}
          </div>
          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={mode === 'save' && !name.trim()}>
              {mode === 'save' ? 'Save' : (
                <>
                  <Download /> Download
                </>
              )}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

function ProfileRow({ ctrl, saved, active, profiles, onApplied }: { ctrl: ShellController; saved: SavedProfile; active: boolean; profiles: ProfileActions; onApplied: () => void }) {
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(saved.name);
  const a = saved.profile.autorun;
  const mounts = saved.profile.mounts ?? [];
  const setMounts = (next: ProfileMount[]) => ctrl.setProfileMounts(saved.id, next);
  return (
    <li className="flex min-w-0 flex-col gap-1.5 rounded-lg border p-2.5">
      <div className="flex items-center gap-2">
        {editing ? (
          <form
            className="flex flex-1 items-center gap-1"
            onSubmit={(e) => {
              e.preventDefault();
              ctrl.renameProfile(saved.id, draft);
              setEditing(false);
            }}
          >
            <Input autoFocus value={draft} aria-label="Profile name" className="h-7" onChange={(e) => setDraft(e.target.value)} />
            <Button type="submit" size="icon-sm" variant="ghost" aria-label="Save name">
              <Check />
            </Button>
            <Button type="button" size="icon-sm" variant="ghost" aria-label="Cancel rename" onClick={() => setEditing(false)}>
              <X />
            </Button>
          </form>
        ) : (
          <>
            <span className="min-w-0 flex-1 truncate font-medium">{saved.name}</span>
            {active && <Badge variant="success-light">active</Badge>}
            <Button
              size="icon-sm"
              variant="ghost"
              aria-label={`Rename ${saved.name}`}
              onClick={() => {
                setDraft(saved.name);
                setEditing(true);
              }}
            >
              <Pencil />
            </Button>
            <Button size="icon-sm" variant="ghost" aria-label={`Export ${saved.name}`} onClick={() => profiles.exportProfile(saved.profile)}>
              <Download />
            </Button>
            <Button size="icon-sm" variant="ghost" aria-label={`Delete ${saved.name}`} onClick={() => ctrl.deleteProfile(saved.id)}>
              <Trash2 />
            </Button>
            <Button
              size="sm"
              onClick={() => {
                profiles.applySaved(saved);
                onApplied();
              }}
            >
              <Play /> Apply
            </Button>
          </>
        )}
      </div>
      <div className="flex flex-wrap gap-1">
        {profileFacts(saved.profile).map((f) => (
          <Badge key={f} variant="outline" className="font-normal">
            {f}
          </Badge>
        ))}
      </div>
      {mounts.length > 0 && (
        <ul className="flex min-w-0 flex-col gap-0.5 text-xs">
          {mounts.map((m, i) => (
            <li key={m.cePath} className="flex min-w-0 items-center gap-2 font-mono">
              <span className="max-w-[45%] shrink-0 truncate">{m.cePath}</span>
              <span className="min-w-0 flex-1 truncate text-muted-foreground" title={m.url}>
                {m.url ?? m.hostDir ?? '(asked for)'}
              </span>
              {m.url && (
                <Button
                  size="icon-sm"
                  variant="ghost"
                  className="size-6"
                  aria-label={`Stop loading ${m.cePath} from its URL`}
                  title="Stop loading from the URL (the folder or archive is asked for instead)"
                  onClick={() => setMounts(mounts.map((x, j) => (j === i ? withoutUrl(x) : x)))}
                >
                  <Unlink />
                </Button>
              )}
              <Button
                size="icon-sm"
                variant="ghost"
                className="size-6"
                aria-label={`Remove mount ${m.cePath}`}
                title="Remove this mount from the profile"
                onClick={() => setMounts(mounts.filter((_, j) => j !== i))}
              >
                <X />
              </Button>
            </li>
          ))}
        </ul>
      )}
      {a && <p className="truncate font-mono text-xs text-muted-foreground">▶ {a.exe}{a.args ? ` ${a.args}` : ''}</p>}
    </li>
  );
}

/** The saved profiles. */
export function ProfilesDialog({
  ctrl,
  open,
  profiles,
  onOpenChange,
  onPaste,
}: {
  ctrl: ShellController;
  open: boolean;
  profiles: ProfileActions;
  onOpenChange: (open: boolean) => void;
  onPaste: () => void;
}) {
  const state = useShell(ctrl);
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-xl">
        <DialogHeader>
          <DialogTitle>Profiles</DialogTitle>
          <DialogDescription>Saved in this browser only. A profile is the same file as the runner's wince-profile.json.</DialogDescription>
        </DialogHeader>
        {state.profiles.length === 0 ? (
          <Empty className="border py-8">
            <EmptyHeader>
              <EmptyTitle className="text-sm">No saved profiles</EmptyTitle>
              <EmptyDescription className="text-xs">Save the current setup, or import a profile file.</EmptyDescription>
            </EmptyHeader>
          </Empty>
        ) : (
          // A plain scroller: Radix ScrollArea wraps content in a display:table box that grows to the longest URL,
          // so nothing truncates and rows run past the dialog on a narrow screen.
          <div className="max-h-[55dvh] min-w-0 overflow-x-hidden overflow-y-auto overscroll-contain">
            <ul className="flex min-w-0 flex-col gap-2">
              {state.profiles.map((p) => (
                <ProfileRow key={p.id} ctrl={ctrl} saved={p} active={state.profile?.id === p.id} profiles={profiles} onApplied={() => onOpenChange(false)} />
              ))}
            </ul>
          </div>
        )}
        <DialogFooter>
          <Button variant="outline" onClick={profiles.pickImport}>
            <FileUp /> Import…
          </Button>
          <Button variant="outline" onClick={onPaste}>
            <ClipboardPaste /> Paste…
          </Button>
          <Button onClick={() => onOpenChange(false)}>Close</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
