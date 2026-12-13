/** Decoding of archive entry names and normalisation of archive paths. */

/** CP437 0x80..0xFF (the IBM PC character set, the zip default when the UTF-8 flag is clear). */
const CP437_HIGH =
  'ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■ ';

export function decodeCp437(bytes: Uint8Array): string {
  let s = '';
  for (const b of bytes) s += b < 0x80 ? String.fromCharCode(b) : CP437_HIGH[b - 0x80];
  return s;
}

function tryDecode(label: string, bytes: Uint8Array): string | null {
  try {
    return new TextDecoder(label, { fatal: true }).decode(bytes);
  } catch {
    return null; // invalid bytes, or the label is not supported by this runtime
  }
}

/**
 * Decodes a zip entry name. With the UTF-8 flag the name is UTF-8. Without it, the bytes are tried as UTF-8 (many
 * tools write UTF-8 without setting the flag), then EUC-KR/CP949 (common for archives made on Korean Windows), then
 * CP437 (the zip default).
 */
export function decodeZipName(bytes: Uint8Array, utf8Flag: boolean): string {
  if (utf8Flag) return new TextDecoder('utf-8').decode(bytes);
  return tryDecode('utf-8', bytes) ?? plausible(tryDecode('euc-kr', bytes)) ?? decodeCp437(bytes);
}

/** Some decoders (ICU in Node) map stray bytes to C1 controls instead of failing: treat those results as invalid. */
function plausible(s: string | null): string | null {
  return s !== null && !/[\u0080-\u009f�]/.test(s) ? s : null;
}

/**
 * Normalises an archive path: '\' → '/', no leading '/', no '.' or empty segments.
 * Returns null for paths that try to leave the root ('..').
 */
export function normalizeArchivePath(name: string): string | null {
  const parts: string[] = [];
  for (const seg of name.replace(/\\/g, '/').split('/')) {
    if (seg === '' || seg === '.') continue;
    if (seg === '..') return null;
    parts.push(seg);
  }
  return parts.join('/');
}

/** The file name without its archive extension(s): "maps.tar" → "maps", "x.zip" → "x". */
export function archiveBaseName(name: string): string {
  const base = name.replace(/\\/g, '/').split('/').pop() ?? name;
  const stripped = base.replace(/\.(zip|7z|tar)$/i, '');
  return stripped || base || 'Archive';
}
