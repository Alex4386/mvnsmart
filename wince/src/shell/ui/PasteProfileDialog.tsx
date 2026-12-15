/** Imports a profile pasted as text: wince-profile.json, a profile script (`export default { ... }`), or a link to one. */
import { ClipboardPaste } from 'lucide-react';
import { useEffect, useState } from 'react';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Textarea } from '@/components/ui/textarea';
import type { ProfileActions } from './use-profiles';

export function PasteProfileDialog({ open, profiles, onOpenChange }: { open: boolean; profiles: ProfileActions; onOpenChange: (open: boolean) => void }) {
  const [text, setText] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (open) setError(null);
  }, [open]);

  const submit = async () => {
    setBusy(true);
    const err = await profiles.importText(text);
    setBusy(false);
    setError(err);
    if (!err) {
      setText('');
      onOpenChange(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle>Import profile from text or link</DialogTitle>
          <DialogDescription>
            Paste a wince-profile.json, a profile script (<code>export default {'{ … }'}</code>), or a link to one (a gist, or any raw file
            URL). A script runs here when it is
            imported, and its host DLLs run in the emulator worker: paste only code you trust.
          </DialogDescription>
        </DialogHeader>
        <Textarea
          aria-label="Profile text"
          aria-invalid={error ? true : undefined}
          className="max-h-[55dvh] min-h-48 font-mono text-xs [field-sizing:fixed]"
          spellCheck={false}
          value={text}
          onChange={(e) => setText(e.target.value)}
          placeholder={'export default {\n  name: "My device",\n  screenWidth: 480,\n  screenHeight: 272,\n};'}
        />
        {error && <p className="text-sm text-destructive">{error}</p>}
        <DialogFooter>
          <Button variant="outline" onClick={() => onOpenChange(false)}>
            Cancel
          </Button>
          <Button disabled={busy || !text.trim()} onClick={() => void submit()}>
            <ClipboardPaste /> Import
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
