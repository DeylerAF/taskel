// The development accounts that `taskel-server seed` creates (server/src/seed.rs). They all share the seed
// password. Tests that change a profile use an account of their own, so these keep their language and their theme.

export const SEED = {
  admin: { email: 'admin@taskel.test', name: 'Taskel Admin' },
  member: { email: 'member@taskel.test', name: 'Taskel Member' },
  acmeAdmin: { email: 'admin@acme.test', name: 'Acme Admin' },
  acmeUser: { email: 'user@acme.test', name: 'Acme User' },
  globexAdmin: { email: 'admin@globex.test', name: 'Globex Admin' },
  globexUser: { email: 'user@globex.test', name: 'Globex User' },
} as const;
