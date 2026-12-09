// api.js: the only place that talks to the Rust server.
// Every call fails loudly: a non-2xx reply throws an Error carrying the server's
// message, and main.js shows it in the banner. Nothing is silently ignored.

async function call(method, path, body) {
  const res = await fetch(path, {
    method,
    headers: body ? { 'Content-Type': 'application/json' } : undefined,
    body: body ? JSON.stringify(body) : undefined,
  });
  const text = await res.text();
  let data;
  try {
    data = text ? JSON.parse(text) : null;
  } catch {
    throw new Error(`Server sent invalid JSON for ${path} (HTTP ${res.status}).`);
  }
  if (!res.ok) {
    throw new Error((data && data.error) || `HTTP ${res.status} for ${path}`);
  }
  return data;
}

export const api = {
  state: () => call('GET', '/api/state'),
  meta: () => call('GET', '/api/meta'),
  analytics: () => call('GET', '/api/analytics'),
  // req: { mode, scope?, focus?, custom_text?, pack? }
  lesson: (req) => call('POST', '/api/lesson', req),
  retry: (id) => call('POST', '/api/retry', { id }),
  // log: [[t_ms, "a"], [t_ms, "\b"], [t_ms, "\u0017"]]
  complete: (id, log) => call('POST', '/api/complete', { id, log }),
  settings: (patch) => call('POST', '/api/settings', patch),
  deletePack: (index) => call('POST', '/api/pack/delete', { index }),
};
