import { config, z } from 'zod';

// The one place the app imports zod from. On its first parse, zod probes whether `new Function` is allowed. The web app
// is served under a Content-Security-Policy that allows no eval (docs/SPEC.md section 3), and the browser reports the probe
// as a violation even though zod catches the error. Jitless mode skips the probe. Parsing a form is just as correct without
// the JIT, so this costs nothing that a person can see.
config({ jitless: true });

export { z };
