/**
 * Whether an address can be reached from Anthropic's cloud, judged by its spelling alone (milestone M5-C). claude.ai and Claude
 * Desktop connect from there, so a server they can use needs a public https address. The page cannot resolve a name, so it refuses
 * what cannot be public without a lookup: an address that is not https, an IP literal, a name of one label and the names reserved
 * for local use. The server checks the address of every outside call itself (`public_address`); this check only warns.
 */

/** Suffixes of names that never leave a private network (RFC 2606, RFC 6761, RFC 8375 and common local domains). */
const LOCAL_SUFFIXES = [
  'localhost',
  'localdomain',
  'local',
  'internal',
  'lan',
  'home.arpa',
  'test',
  'example',
  'invalid',
];

export function isPublicHttpsAddress(address: string): boolean {
  let url: URL;
  try {
    url = new URL(address);
  } catch {
    return false;
  }
  if (url.protocol !== 'https:') {
    return false;
  }
  // The host of an IPv6 literal keeps its brackets; a trailing dot of a name is the same name.
  const host = url.hostname.toLowerCase().replace(/\.$/, '');
  if (host === '' || host.startsWith('[') || /^[0-9.]+$/.test(host)) {
    return false;
  }
  if (!host.includes('.')) {
    return false;
  }
  return !LOCAL_SUFFIXES.some((suffix) => host === suffix || host.endsWith(`.${suffix}`));
}
