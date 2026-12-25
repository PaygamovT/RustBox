// The editor of the film runs in a frame; this answers there for the agent on the PC (film.js knows
// the answers), before the editor's own scripts start.
(() => {
  const film = window.top.__film;
  const real = window.fetch;
  window.fetch = async (url, init = {}) => {
    const path = String(url);
    if (!path.startsWith('/api/')) return real(url, init);
    const answer = film.agent(init.method ?? 'GET', path, init.body && JSON.parse(init.body));
    return new Response(JSON.stringify(answer ?? { error: 'not in the film' }), { status: answer ? 200 : 404 });
  };
  window.EventSource = class extends EventTarget {
    constructor() {
      super();
      film.stream = (name, data) => this.dispatchEvent(new MessageEvent(name, { data: JSON.stringify(data) }));
      queueMicrotask(() => this.onopen?.());
    }
  };
})();
