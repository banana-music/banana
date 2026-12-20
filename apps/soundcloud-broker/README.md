# SoundCloud broker

This Worker keeps Banana's SoundCloud app secret and shared catalog token on the server. It handles catalog search, track and playlist reads, permalink resolution, and the authorization code exchange. Audio still plays through the SoundCloud Widget.

## Run locally

From this directory, run `npm test` for mocked API checks and `npx wrangler@4 dev` for the local Worker. Without credentials, `GET /v1/status` returns `{"available":false}` and the other routes return HTTP 503.

## Deploy

1. Use a Cloudflare Workers Free account. Authenticate Wrangler with an account token that can deploy Workers and create Durable Objects. Run `npx wrangler@4 deploy`.
2. Register `banana://soundcloud/callback` as the redirect URI on the SoundCloud app.
3. Run `npx wrangler@4 secret put SOUNDCLOUD_CLIENT_ID`, then `npx wrangler@4 secret put SOUNDCLOUD_CLIENT_SECRET`. Enter each credential at Wrangler's prompt.
4. Confirm `GET /v1/status` on the deployed Worker reports `available: true`. The desktop integration uses the Worker's HTTPS origin.

The SQLite Durable Object stores the shared app token and rotates its refresh token in one place. Cloudflare limits calls by IP. The Durable Object also caps the broker's aggregate API requests at 40 per rolling minute and new client-credentials grants at 20 per rolling 12 hours. The broker passes through SoundCloud's numeric quota headers. Account tokens belong in the desktop credential store. The desktop must generate a PKCE verifier, check OAuth state and use the registered callback before calling the exchange route.

The Worker does not store catalog results, search terms or account content. Desktop metadata caching should end with the app session. Cloudflare request and invocation logging is disabled in the Worker configuration.

[SoundCloud API guide](https://developers.soundcloud.com/docs/api/guide)
[API terms](https://developers.soundcloud.com/docs/api/terms-of-use)
