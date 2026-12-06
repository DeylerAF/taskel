// The query keys of the AI models panel, in one place so that the hooks of the connections and of the assistant refresh each
// other without importing each other (docs/SPEC.md section 4, data: array keys per area).

/** The connections (`GET /admin/model-connections`). */
export const MODEL_CONNECTIONS_KEY = ['model-connections'] as const;

/** The assistant's settings (`GET /admin/assistant`). */
export const ASSISTANT_SETTINGS_KEY = ['assistant-settings'] as const;

/** The server's description (`GET /meta`), which carries `assistant_enabled`. Its key starts with `meta` and the address. */
export const META_KEY = ['meta'] as const;
