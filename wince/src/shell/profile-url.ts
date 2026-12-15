/**
 * Profiles shared as a link: a raw file URL (a gist's Raw button, raw.githubusercontent.com, any CORS-enabled host),
 * or a gist / GitHub file page, which is turned into its raw URL (the pages themselves cannot be fetched cross-origin).
 */

/** The pasted text when it is a single http(s) URL, else null. */
export function profileUrlFromText(text: string): URL | null {
  const t = text.trim();
  if (!/^https?:\/\/\S+$/i.test(t)) return null;
  try {
    return new URL(t);
  } catch {
    return null;
  }
}

/** The URL the profile text is fetched from. */
export function rawProfileUrl(url: URL): string {
  const parts = url.pathname.split('/').filter(Boolean);
  if (url.hostname === 'gist.github.com' && parts.length >= 2) {
    // gist.github.com/<user>/<id>[/<revision>]: the raw of the gist's first file.
    const [user, id, rev] = parts;
    return `https://gist.githubusercontent.com/${user}/${id}/raw${rev ? `/${rev}` : ''}`;
  }
  if (url.hostname === 'github.com' && parts[2] === 'blob' && parts.length >= 5) {
    // github.com/<owner>/<repo>/blob/<ref>/<path>
    const [owner, repo, , ...rest] = parts;
    return `https://raw.githubusercontent.com/${owner}/${repo}/${rest.join('/')}`;
  }
  return url.href;
}

/** A profile name from the URL's file name (`v5w.wince-profile.js` -> `v5w`), or null for a bare gist raw URL. */
export function profileNameFromUrl(url: URL): string | null {
  const last = url.pathname.split('/').filter(Boolean).pop() ?? '';
  if (!/\.(json|m?js)$/i.test(last)) return null;
  const name = decodeURIComponent(last).replace(/(\.wince-profile)?\.(json|m?js)$/i, '');
  return name || null;
}

/** Fetches the profile text; throws an Error with a message for the user. */
export async function fetchProfileText(url: URL): Promise<string> {
  const raw = rawProfileUrl(url);
  let r: Response;
  try {
    r = await fetch(raw, { cache: 'no-store' });
  } catch {
    throw new Error(`Could not fetch ${raw}: the host is unreachable or does not allow cross-origin requests (use the gist's Raw link).`);
  }
  if (!r.ok) throw new Error(`Could not fetch ${raw}: HTTP ${r.status}`);
  return r.text();
}
