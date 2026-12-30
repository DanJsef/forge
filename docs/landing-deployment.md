# Landing page deployment

`.github/workflows/landing.yml` builds, tests and deploys the landing page (`src/landing/`) to Cloudflare Workers Static Assets on every push to `main` and on manual dispatch. One deploy runs at a time; a failing check blocks the deploy. The Worker is configured in `wrangler.jsonc` (static only, `forge-landing`, serving `dist-landing/`). Security and cache headers live in `src/landing/public/_headers`.

## One-time setup (operator)

### 1. Cloudflare API token

In Cloudflare, create a custom API token with:

- Account: Workers Scripts (edit)
- Zone: Workers Routes (edit), on `danieljosef.dev`
- Zone: Zone (read), on `danieljosef.dev`
- Optional: Account: Account Settings (read)

### 2. GitHub repository secrets

In the repository's Settings → Secrets and variables → Actions, add:

- `CLOUDFLARE_API_TOKEN`: the token above
- `CLOUDFLARE_ACCOUNT_ID`: the Cloudflare account ID

### 3. Custom domain

`wrangler.jsonc` attaches the custom domain `forge.danieljosef.dev` on deploy. The `danieljosef.dev` zone must be on the same Cloudflare account. `workers.dev` and preview URLs are off.

### 4. First deploy

Run the workflow manually (Actions → Landing page → Run workflow), then check:

```sh
# 200 with the security headers
curl -sI https://forge.danieljosef.dev/ | grep -iE '^HTTP|x-content-type-options|referrer-policy|x-frame-options'

# A long immutable cache on a hashed asset
asset=$(curl -s https://forge.danieljosef.dev/ | grep -oE '/assets/[^"]+\.js' | head -1)
curl -sI "https://forge.danieljosef.dev$asset" | grep -i cache-control

# noindex is present
curl -s https://forge.danieljosef.dev/ | grep -o 'name="robots" content="noindex"'

# Unknown paths return 404
curl -sI https://forge.danieljosef.dev/nope | head -1
```
