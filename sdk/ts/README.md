# `@yunexal/panel-sdk`

Typed TypeScript SDK for Yunexal Panel HTTP and WebSocket APIs. Works in Node 18+, Bun, Deno, and browsers with zero runtime dependencies.

## Authentication

Two modes are supported:

1. **Stateless API key** (scripts, bots, CI, backend services): sends `Authorization: Bearer <key>` (and optional `X-Act-As: <username|uid>`). Configure the key in Admin Panel > Settings > API Key or via `YUNEXAL_API_KEY`.
2. **Browser session cookie**: uses `credentials: "same-origin"` after `client.auth.login(username, password)`.

## Quick start (API key)

```ts
import { YunexalClient } from "@yunexal/panel-sdk";

const panel = new YunexalClient({
  baseUrl: "https://panel.example.com",
  apiKey: process.env.YUNEXAL_API_KEY,
  // Optional: act as a specific admin user instead of the default root account
  // actAs: "nestorchurin",
});

const { containers } = await panel.servers.list();
console.log(containers);

await panel.servers.restart(1);
const stats = await panel.servers.stats(1);
console.log(`CPU ${stats.cpu.toFixed(1)}%`);
```

## Console WebSocket (browser or Node 22+)

```ts
const conn = panel.servers.connectConsole(1, {
  onOutput: (chunk) => process.stdout.write(chunk),
  onStats: (frame) => console.log(frame.cpu, frame.ram),
});

conn.sendCommand("say server restart in 60s");
```

## OpenAPI 3.1 Schema

Every running instance exposes its live machine-readable schema at `GET /api/openapi.json` (or `await panel.openapi()`).

## Build

```bash
npm run build
```
