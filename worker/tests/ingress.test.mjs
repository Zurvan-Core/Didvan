import { strict as assert } from "node:assert";
import test from "node:test";
import worker from "../ingress.mjs";

const settings = {
  ENABLED: "true",
  ORIGIN_TOKEN: "a".repeat(64),
  PUBLIC_HOST: "edge.example.invalid",
  ORIGIN_HOST: "origin.example.invalid",
  WS_PATH: "/service",
};
const entry = "https://edge.example.invalid/service";
const request = (url = entry, headers = {}, method = "GET") =>
  new Request(url, { method, headers: { Upgrade: "websocket", ...headers } });

test("disabled or invalid configuration never contacts the core", async t => {
  const outbound = t.mock.method(globalThis, "fetch", () => assert.fail());
  for (const change of [
    { ORIGIN_TOKEN: undefined }, { ORIGIN_TOKEN: "b" }, { ORIGIN_TOKEN: "z".repeat(64) },
    { ENABLED: "false" }, { ENABLED: undefined }, { PUBLIC_HOST: "" },
    { ORIGIN_HOST: "edge.example.invalid" }, { ORIGIN_HOST: "localhost" },
    { ORIGIN_HOST: "127.0.0.1" }, { ORIGIN_HOST: "user@origin.example.invalid" },
    { ORIGIN_HOST: "origin.example.invalid/" }, { WS_PATH: "/../admin" },
    { WS_PATH: "/service?dest=other" }, { WS_PATH: "" },
  ]) {
    assert.equal((await worker.fetch(request(), { ...settings, ...change })).status, 503);
  }
  assert.equal(outbound.mock.callCount(), 0);
});

test("only the configured WSS endpoint is accepted", async t => {
  const outbound = t.mock.method(globalThis, "fetch", () => assert.fail());
  for (const [incoming, expected] of [
    [request(entry.replace("https:", "http:")), 404],
    [request(entry.replace("edge.", "other.")), 404],
    [request(entry.replace("/service", ":8443/service")), 404],
    [request(entry + "/other"), 404],
    [request(entry + "?dest=example.org"), 404],
    [request(entry, {}, "POST"), 404],
    [new Request(entry), 426],
    [request(entry, { Upgrade: "h2c" }), 426],
    [request(entry, { Origin: "https://browser.example.invalid" }), 400],
    [request(entry, { "Sec-WebSocket-Protocol": "data" }), 400],
  ]) {
    assert.equal((await worker.fetch(incoming, settings)).status, expected);
  }
  assert.equal(outbound.mock.callCount(), 0);
});

test("an upgrade uses the fixed destination and does not forward client credentials", async t => {
  const tunnel = { status: 101, webSocket: {} };
  const outbound = t.mock.method(globalThis, "fetch", async () => tunnel);
  const incoming = request(entry, {
    "X-Didvan-Worker": "spoofed", Upgrade: "WebSocket", "X-Forwarded-Host": "other.invalid",
    "CF-Connecting-IP": "192.0.2.1", Cookie: "session=test", Authorization: "Bearer test",
  });
  assert.equal(await worker.fetch(incoming, settings), tunnel);
  assert.deepEqual(outbound.mock.calls.map(call => call.arguments), [[
    "https://origin.example.invalid/service",
    { method: "GET", headers: { Upgrade: "websocket", "X-Didvan-Worker": settings.ORIGIN_TOKEN }, redirect: "manual" },
  ]]);
});

test("no upstream response, redirect or exception details escape", async t => {
  const outbound = t.mock.method(globalThis, "fetch");
  for (const value of [
    new Response("private"),
    Response.redirect("https://other.invalid"),
    { status: 101, webSocket: null },
    new Error("private"),
  ]) {
    outbound.mock.mockImplementation(async () => {
      if (value instanceof Error) throw value;
      return value;
    });
    const result = await worker.fetch(request(), settings);
    assert.equal(result.status, 502);
    assert.equal(await result.text(), "");
    assert.equal(result.headers.get("Location"), null);
    assert.equal(result.headers.get("Cache-Control"), "no-store");
  }
  assert.equal(outbound.mock.callCount(), 4);
});
