import { describe, expect, it } from 'vitest';
import { profileNameFromUrl, profileUrlFromText, rawProfileUrl } from './profile-url';

const url = (s: string) => profileUrlFromText(s)!;

describe('profile links', () => {
  it('treats a single http(s) URL as a link, anything else as profile text', () => {
    expect(profileUrlFromText('  https://example.com/p.json\n')?.href).toBe('https://example.com/p.json');
    expect(profileUrlFromText('{"screenWidth":320}')).toBeNull();
    expect(profileUrlFromText('export default { url: "https://example.com" }')).toBeNull();
    expect(profileUrlFromText('ftp://example.com/p.json')).toBeNull();
  });

  it('turns gist and GitHub file pages into raw URLs', () => {
    expect(rawProfileUrl(url('https://gist.github.com/someone/0123abcd'))).toBe('https://gist.githubusercontent.com/someone/0123abcd/raw');
    expect(rawProfileUrl(url('https://gist.github.com/someone/0123abcd/rev1#file-p-js'))).toBe(
      'https://gist.githubusercontent.com/someone/0123abcd/raw/rev1',
    );
    expect(rawProfileUrl(url('https://github.com/o/r/blob/main/dir/p.wince-profile.js'))).toBe(
      'https://raw.githubusercontent.com/o/r/main/dir/p.wince-profile.js',
    );
  });

  it('leaves raw URLs alone', () => {
    const raw = 'https://gist.githubusercontent.com/someone/0123abcd/raw/abc/p.wince-profile.js';
    expect(rawProfileUrl(url(raw))).toBe(raw);
  });

  it('names a profile after the linked file', () => {
    expect(profileNameFromUrl(url('https://gist.githubusercontent.com/s/i/raw/abc/my%20device.wince-profile.js'))).toBe('my device');
    expect(profileNameFromUrl(url('https://example.com/p.json'))).toBe('p');
    expect(profileNameFromUrl(url('https://gist.githubusercontent.com/s/i/raw'))).toBeNull();
  });
});
