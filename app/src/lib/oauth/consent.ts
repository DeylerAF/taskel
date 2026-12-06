/**
 * The consent page and its addresses (milestone M5-C, docs/milestones/M5-oauth.md, App). The page is `/oauth/consent/`, with the
 * request id of the authorization as its `request` parameter. The server answers the browser's next address after an approval or
 * a denial; the page goes only there.
 */

/** The path of the consent page, which the server's authorization redirect names with the request id. */
export const CONSENT_PATH = '/oauth/consent/';

/**
 * A request id is 43 characters of base64url (the server draws 32 random bytes). A value of another shape never reaches the
 * server: the page shows the request as gone at once.
 */
const REQUEST_ID = /^[A-Za-z0-9_-]{16,128}$/;

/** The request id named by the `request` parameter, or null when the parameter is missing or cannot be one. */
export function requestIdOf(value: string | null): string | null {
  return value !== null && REQUEST_ID.test(value) ? value : null;
}

/** The address of the consent page for a request, which the sign-in page returns to after signing in. */
export function consentAddressOf(requestId: string): string {
  return `${CONSENT_PATH}?request=${encodeURIComponent(requestId)}`;
}

/**
 * The address the browser goes to after an answer: the `redirect_to` of the server, when it is an http or https address. The
 * page goes to that exact text. Any other scheme (a `javascript:` or `data:` address, for example) is refused, and so is a text
 * that is not an address at all.
 */
export function answerAddressOf(redirectTo: string): string | null {
  let url: URL;
  try {
    url = new URL(redirectTo);
  } catch {
    return null;
  }
  return url.protocol === 'https:' || url.protocol === 'http:' ? redirectTo : null;
}
