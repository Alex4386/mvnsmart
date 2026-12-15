/**
 * Profile actions for the menus and dialogs: apply (mounting archive URLs and asking for the other mounts), import
 * from a .json file, export, and offering a wince-profile.json found in something just mounted.
 */
import { useCallback, useRef } from 'react';
import { toast } from 'sonner';
import type { ShellController } from '../controller';
import type { CollectedFolder } from '../mount';
import { downloadText } from '../profile-file';
import { pluginCount } from '../host-dlls';
import { fetchProfileText, profileNameFromUrl, profileUrlFromText } from '../profile-url';
import { parseProfileFile, parseProfileText, profileFileName, profileToText, type DeviceProfile, type SavedProfile } from '../profiles';
import type { FoundProfile, MountActions } from './use-mount';

/** Extensions offered by the profile import picker. */
export const PROFILE_ACCEPT = '.json,.js,.mjs,application/json,text/javascript';

export interface ProfileActions {
  /** `folder`: a folder already collected that takes the profile's first waiting mount. */
  apply: (profile: DeviceProfile, meta?: { id?: string | null; name?: string }, folder?: CollectedFolder) => void;
  applySaved: (saved: SavedProfile) => void;
  /** Opens the file picker; the chosen files are saved to the list (and the last one applied). */
  pickImport: () => void;
  importInput: React.RefObject<HTMLInputElement | null>;
  onImportInput: (files: FileList | null) => void;
  /** Imports a pasted profile (JSON, script, or a link to one); resolves to an error message, or null when it was saved. */
  importText: (text: string) => Promise<string | null>;
  exportProfile: (profile: DeviceProfile) => void;
  /** Called by useMount when a mounted folder holds a profile. */
  onFound: (found: FoundProfile) => void;
}

export function useProfiles(ctrl: ShellController, mount: MountActions): ProfileActions {
  const importInput = useRef<HTMLInputElement>(null);

  const apply = useCallback(
    (profile: DeviceProfile, meta: { id?: string | null; name?: string } = {}, folder?: CollectedFolder) => {
      const urls = ctrl.applyProfile(profile, meta);
      if (folder && ctrl.state.profile?.pending.length) ctrl.mountFolder(folder);
      for (const m of urls) if (m.url) mount.mountUrl(m.url, m.cePath);
      const ask = ctrl.state.profile?.pending.filter((p) => !urls.some((u) => u.cePath === p)) ?? [];
      const name = ctrl.state.profile?.name ?? 'Profile';
      if (ask.length) {
        toast.info(`Applied "${name}"`, {
          description: `Mount a folder or archive for ${ask.join(', ')}${profile.autorun ? '; the program starts when everything is mounted' : ''}.`,
          duration: 10_000,
        });
      } else {
        toast.success(`Applied "${name}"`, { description: ctrl.state.running ? 'Device settings apply at the next run.' : undefined });
      }
    },
    [ctrl, mount],
  );

  const applySaved = useCallback((s: SavedProfile) => apply(s.profile, { id: s.id, name: s.name }), [apply]);

  const onImportInput = useCallback(
    (files: FileList | null) => {
      void (async () => {
        for (const file of Array.from(files ?? [])) {
          const r = await parseProfileFile(file.name, await file.text());
          if (!r.ok) {
            toast.error(`${file.name} is not a valid profile`, { description: r.error });
            continue;
          }
          const name = r.profile.name ?? file.name.replace(/(\.wince-profile)?\.(json|m?js)$/i, '');
          const saved = ctrl.saveProfile(name, r.profile);
          toast.success(`Imported "${saved.name}"`, { action: { label: 'Apply', onClick: () => applySaved(saved) } });
        }
      })();
    },
    [ctrl, applySaved],
  );

  const importText = useCallback(
    async (text: string) => {
      // A link (a gist, a raw file) is fetched and imported like its text.
      const url = profileUrlFromText(text);
      let fallbackName = 'Pasted profile';
      if (url) {
        try {
          text = await fetchProfileText(url);
        } catch (e) {
          return (e as Error).message;
        }
        fallbackName = profileNameFromUrl(url) ?? 'Imported profile';
      }
      const r = await parseProfileText(text);
      if (!r.ok) return r.error;
      const saved = ctrl.saveProfile(r.profile.name ?? fallbackName, r.profile);
      toast.success(`Imported "${saved.name}"`, { action: { label: 'Apply', onClick: () => applySaved(saved) } });
      return null;
    },
    [ctrl, applySaved],
  );

  const exportProfile = useCallback((profile: DeviceProfile) => {
    downloadText(profileFileName(profile.name), profileToText(profile));
  }, []);

  const onFound = useCallback(
    ({ folder, cePath, profile }: FoundProfile) => {
      const name = profile.name ?? folder.name;
      const code = pluginCount(profile.hostDlls);
      const parts = [
        name !== folder.name ? `"${name}"` : '',
        profile.script ? 'It is a script: applying it runs its code (from this folder) here and in the emulator worker.' : '',
        code ? `Runs ${code} plugin DLL${code === 1 ? '' : 's'} (JavaScript/WebAssembly code from this folder) in the emulator worker.` : '',
      ];
      toast.info(`"${folder.name}" has a device profile`, {
        description: parts.filter(Boolean).join(' ') || undefined,
        duration: 15_000,
        action: {
          label: 'Apply',
          onClick: () => {
            // The folder holding the profile is the profile's first mount when none names where it was put.
            const mounts = profile.mounts ?? [];
            const here = mounts.some((m) => m.cePath.toLowerCase() === cePath.toLowerCase());
            if (mounts.length && !here && !ctrl.state.running) ctrl.unmount(cePath);
            apply(profile, { name }, mounts.length && !here && !ctrl.state.running ? folder : undefined);
          },
        },
      });
    },
    [ctrl, apply],
  );

  return {
    apply,
    applySaved,
    pickImport: () => importInput.current?.click(),
    importInput,
    onImportInput,
    importText,
    exportProfile,
    onFound,
  };
}
