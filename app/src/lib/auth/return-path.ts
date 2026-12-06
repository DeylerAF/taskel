/**
 * Where the sign-in page goes after a sign-in: the `next` address of `/login/?next=<path>` (milestone M5-C). The consent page
 * sends a signed-out person there and expects the same request back. Only a path of this app is taken. Anything else, an
 * address of another site, a protocol-relative address, a backslash or a control character, is refused, and the person goes
 * to the home page of their kind as before.
 */

/** A base that no real address has: a relative path is resolved against it, and any other origin is then refused. */
const PROBE_BASE = 'http://return-path.invalid';

/** A longer value is refused: the paths of this app are short. */
const MAX_LENGTH = 2048;

function hasControlCharacter(value: string): boolean {
  for (const char of value) {
    const code = char.codePointAt(0) ?? 0;
    if (code < 0x20 || code === 0x7f) {
      return true;
    }
  }
  return false;
}

/**
 * The path and query of `value` when it is a path of this app, or null. The fragment is dropped, so the result is always a
 * path that the router can open inside the app.
 */
export function appPathOf(value: string | null | undefined): string | null {
  if (typeof value !== 'string' || value.length === 0 || value.length > MAX_LENGTH) {
    return null;
  }
  if (
    !value.startsWith('/') ||
    value.startsWith('//') ||
    value.includes('\\') ||
    hasControlCharacter(value)
  ) {
    return null;
  }
  let url: URL;
  try {
    url = new URL(value, PROBE_BASE);
  } catch {
    return null;
  }
  // A dot segment can turn a path into one that starts with two slashes: `/.//host` resolves to `//host`, which a browser reads as
  // another site. The check of the raw value above cannot see that, so the resolved path is checked as well.
  if (url.origin !== PROBE_BASE || url.pathname.startsWith('//')) {
    return null;
  }
  return `${url.pathname}${url.search}`;
}
