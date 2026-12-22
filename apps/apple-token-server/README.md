# Backup token server for Apple Music

A small Cloudflare Worker that signs short-lived Apple Music developer tokens with the owner's own Apple key. Banana uses the token of Apple's web player first and asks this server only when that one can't be used ([docs/apple-music.md](../../docs/apple-music.md)). The private key stays in a Cloudflare secret and never ships in Banana.

It has no dependencies. `npm test` in this folder runs its tests, and so does the one in the root. They make a throwaway key on every run.

## How it answers

| Address | Answer |
|---|---|
| `GET /v1/token` | `{"token":"...","expiresAt":1800043200}`, with `expiresAt` in Unix seconds |
| `GET /v1/status` | Plain text for the owner: which setting is fine, missing or badly shaped, never a value |

| Status | `error` | When |
|---|---|---|
| 404 | `not_found` | Any other path |
| 405 | `method_not_allowed` | Anything but GET |
| 429 | `rate_limited` | More than 10 requests a minute from one client |
| 503 | `not_set_up` | A setting is missing or can't be used |
| 503 | `disabled` | The off switch is on |
| 503 | `no_limiter` | Cloudflare's rate limiter is missing or failing |

Without its settings the server stays up and answers `not_set_up`. Banana then goes on to its next token, and no new version of Banana is needed once the key is there.

## Adding the Apple key

1. In [Apple's developer portal](https://developer.apple.com/account/resources/identifiers/list), under **Identifiers**, add a **Media ID** with **MusicKit** switched on. Apple shows its description to listeners when they sign in, so call it Banana.
2. Under **Keys**, add a key with **Media Services** switched on, choose that Media ID and download the `AuthKey_XXXXXXXXXX.p8` file. Apple lets you download it only once. The 10 characters in its name are the key ID. The team ID is under **Membership details**.
3. In the [Cloudflare dashboard](https://dash.cloudflare.com/?to=/:account/workers-and-pages), open **Workers & Pages**, then **banana-apple-token**, then **Settings**. Under **Variables and Secrets** choose **Add** and add these three, each with the type **Secret**:

   | Variable name | Value |
   |---|---|
   | `APPLE_TEAM_ID` | The team ID |
   | `APPLE_KEY_ID` | The key ID |
   | `APPLE_PRIVATE_KEY` | Everything in the `.p8` file. Open it with Notepad, select all and copy. Lost line breaks don't matter. |
4. Press **Deploy**.
5. Open `/v1/status` on the server's address. It should end with "Ready". Keep the `.p8` file in a password manager and delete the download.

Then run `node scripts/check.mjs https://<address>`. It asks the server for a token and asks Apple whether it accepts it, without showing the token.

## Switching off, new key, taking it down

- **Off:** add a variable `DISABLED` of the type **Text** with the value `true` in the same place and press **Deploy**. Then check that `/v1/status` says it is switched off. Delete it, or set it to `false`, to switch the server on again. Tokens already handed out work until they expire, at most 12 hours later.
- **New key:** make it at Apple, then replace `APPLE_KEY_ID` and `APPLE_PRIVATE_KEY` together. New requests use it at once. Wait 12 hours before you revoke the old key, so that nobody is cut off. If the old key leaked, revoke it immediately.
- **Taking it down:** in the Worker's settings under **Domains & Routes**, remove the domain, then delete the Worker. Banana carries on without a backup.

## Deploy

```
npx wrangler@4.177.0 deploy --domain tokens.example.com
```

Use a name on a domain that is in the same Cloudflare account. Banana keeps the address it was built with, and a name of your own can be pointed at another server later. Cloudflare makes the DNS record and the certificate. The name shows up in public certificate logs. The address isn't in this folder, because it belongs to whoever runs the server. Release builds of Banana get it through `BANANA_APPLE_TOKEN_SERVER`.

## Token life

Apple allows at most 15777000 seconds, about six months ([Apple](https://developer.apple.com/documentation/applemusicapi/generating-developer-tokens)). This server uses 12 hours.

MusicKit gets its token once, at the start of Banana's Apple player, so a new token means restarting that player. Banana does it between songs during the last hour, and two minutes before the end if there was no gap. The server hands out a signed token again for at most one hour, so everybody gets at least 11 hours.

## What this protects, and what it does not

It protects the private key. It doesn't protect tokens: the address is public, Banana is open source, and anybody can ask for a token or copy one out of the app. A token signs in nobody. A listener's library also needs that listener's own sign-in.

These limit abuse: the 12 hour life, 10 requests a minute per client, the off switch, and revoking the key at Apple. An IPv6 client is counted by the first half of its address. Other people's use counts against the owner's developer account, and Apple could throttle or block it.

`ORIGINS` is an optional comma-separated list for the token's `origin` claim. With it, Apple accepts the token only from those origins. Whether Apple takes `banana-apple://player`, the origin of Banana's player, needs a test with a real key, so leave it empty until then. A script can send any origin it likes.

## Cloudflare's free plan

| Limit | Value |
|---|---|
| Requests | [100,000 a day](https://developers.cloudflare.com/workers/platform/limits/), shared by all Workers of the account and reset at midnight UTC. After that Cloudflare answers with an error, and Banana goes on without the backup. The paid plan starts at $5 a month. |
| CPU time | 10 ms per request |
| Rate limiter | [Approximate, and counted separately in each Cloudflare location](https://developers.cloudflare.com/workers/runtime-apis/bindings/rate-limit/) |

Every request to the server counts toward the 100,000, also refused ones and those to other paths. A flood can therefore use them up, and then the account's other Workers stop until midnight UTC as well. One free [rate limiting rule](https://developers.cloudflare.com/waf/rate-limiting-rules/) for the path `/v1/token` stops such requests there before they reach the Worker, but not those to other paths. The free plan's rule can't look at the host name, so a rule for all paths would cover the whole domain. If other Workers matter to you, give this one an account of its own or use the paid plan.

## Logs

The code writes no logs, and `wrangler.jsonc` turns Workers Logs off. The client's address is only the rate limiter's counter key. Cloudflare still handles every request, and whoever owns the account can watch requests live.
