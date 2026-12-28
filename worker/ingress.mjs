const hostname = /^(?=.{1,253}$)(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z]{2,63}$/;
const path = /^\/[a-zA-Z0-9_-]{1,96}$/;
const reject = status => new Response(null, { status, headers: { "Cache-Control": "no-store" } });

export default {
  async fetch(request, env) {
    const { PUBLIC_HOST, ORIGIN_HOST, WS_PATH, ORIGIN_TOKEN } = env;
    if (env.ENABLED !== "true" || !hostname.test(PUBLIC_HOST) || !hostname.test(ORIGIN_HOST)
        || typeof ORIGIN_TOKEN !== "string" || !/^[a-fA-F0-9]{64}$/.test(ORIGIN_TOKEN)
        || PUBLIC_HOST === ORIGIN_HOST || !path.test(WS_PATH)) return reject(503);
    const url = new URL(request.url);
    if (url.protocol !== "https:" || url.host !== PUBLIC_HOST || url.pathname !== WS_PATH
        || url.search || url.hash || request.method !== "GET") return reject(404);
    if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") return reject(426);
    if (request.headers.has("Sec-WebSocket-Protocol") || request.headers.has("Origin")
        || request.body !== null) return reject(400);
    try {
      const upstream = await fetch("https://" + ORIGIN_HOST + WS_PATH, {
        method: "GET",
        redirect: "manual",
        headers: { Upgrade: "websocket", "X-Didvan-Worker": ORIGIN_TOKEN },
      });
      if (upstream.status === 101 && upstream.webSocket) return upstream;
      await upstream.body?.cancel();
    } catch {
      return reject(502);
    }
    return reject(502);
  },
};
