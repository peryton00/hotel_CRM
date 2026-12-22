# Deploy the customer menu to Cloudflare Workers

The customer menu uses Next.js with OpenNext. Render runs the Rust API and Supabase stores cloud data.

## 1. Commit the changes

Commit the customer-menu source changes, package.json, package-lock.json, wrangler.jsonc, open-next.config.ts and public/_headers. Keep actual .env and .dev.vars files out of Git. Rebuild the CRM with its updated configuration.

## 2. Connect GitHub

Open [Cloudflare Dashboard](https://dash.cloudflare.com/), select your account, then Workers & Pages. Create a Worker using the Git repository import option. Connect GitHub and select this repository.

| Setting | Value |
|---|---|
| Worker name | gurukripadhaba-menu |
| Production branch | Your production branch |
| Root directory | customer-menu |
| Build command | npm run build:cloudflare |
| Deploy command | npm run deploy:cloudflare |
| Install command, if requested | npm ci |

Do not set a static output directory. Wrangler uses .open-next/worker.js and .open-next/assets. Keep other branch deployments disabled until their environments are configured. If renaming the Worker, change both name and services[0].service in wrangler.jsonc.

## 3. Configure build variables

Before deploying, set these under Settings → Build → Build variables and secrets.

| Key | Value |
|---|---|
| NODE_VERSION | 24.14.0 |
| NEXT_PUBLIC_API_URL | https://hotel-crm-api-vpxu.onrender.com |
| NEXT_PUBLIC_RESTAURANT_ID | 00000000-0000-0000-0000-000000000001, if this is the production restaurant ID |
| NEXT_PUBLIC_SUPABASE_URL | Your existing Supabase project URL |
| NEXT_PUBLIC_SUPABASE_PUBLISHABLE_KEY | Your existing Supabase publishable key |
| NEXT_PUBLIC_SUPABASE_ANON_KEY | Optional legacy anon key. Omit when using only the publishable key |

Get the URL from your project's Connect dialog and the publishable key from Settings → API Keys in [Supabase Dashboard](https://supabase.com/dashboard).

Phone login reads NEXT_PUBLIC_SUPABASE_PUBLISHABLE_KEY. Realtime accepts the same key. If both keys are set, use the same Supabase project. These public values are compiled into the browser application. Never use a service-role key, JWT signing secret, database password or device-sync token here.

Build variables are required even if the same values exist in runtime settings. Rebuild after changing public variables.

## 4. Deploy and copy the domain

Save and deploy. Copy the exact HTTPS URL from the Worker dashboard. It has the form https://gurukripadhaba-menu.YOUR_ACCOUNT_SUBDOMAIN.workers.dev.

For a custom domain, use Settings → Domains & Routes → Add → Custom Domain and follow the DNS instructions.

## 5. Connect Render and the CRM

Open [Render Dashboard](https://dashboard.render.com/) → API service → Environment. Add the new HTTPS origin to ALLOWED_ORIGINS without a path or trailing slash. Preserve other origins actually used by your CRM and local testing.

An example value follows. Replace YOUR_ACCOUNT_SUBDOMAIN before saving.

    ALLOWED_ORIGINS=https://gurukripadhaba-menu.YOUR_ACCOUNT_SUBDOMAIN.workers.dev,http://tauri.localhost,https://tauri.localhost,tauri://localhost,http://localhost:4200,http://127.0.0.1:4200,http://localhost:3002,http://127.0.0.1:3002

Redeploy Render. Existing DATABASE_URL, DEVICE_SYNC_URL, DEVICE_SYNC_TOKEN and Supabase values remain applicable.

In CRM Settings, save the exact Cloudflare URL in Customer Mobile Menu URL. This replaces any old saved URL in local settings and the restaurant profile. Generate new table QR codes. Existing printed codes pointing to a previous provider's hostname need replacement or a redirect from that hostname.

If using authentication redirects, update Supabase Authentication → URL Configuration with the new origin and callback paths. The current phone OTP flow does not itself use a redirect callback.

## 6. Verify

- Open the home page and browse the menu without a table.
- Open a table QR link and confirm its table and restaurant.
- Seat the table in the running CRM and confirm ordering becomes available.
- Submit a test order and confirm it arrives once.
- Verify order history and realtime updates.
- Settle the bill and verify ordering closes and feedback appears.
- Inspect browser requests for CORS errors.

Avoid Cache Everything rules on private order history, receipts and checkout responses.

## Local development and CLI deployment

Use npm run dev inside customer-menu for the local server on port 3002. Copy .env.example to .env.local and replace placeholders.

For a production build, use process environment variables or .env.production.local. A local .env.local can override production file values. Check the API URL before building. The Git-connected build avoids local ignored files.

    cd customer-menu
    npm ci
    npm run typecheck
    npm run build:cloudflare
    npx wrangler login
    npm run deploy:cloudflare

The deploy script uses the already-built output. Build first after each source or environment change. Use npm run preview:cloudflare for a local Workers runtime preview. OpenNext recommends Linux CI or WSL if Windows-specific issues occur.

The configuration uses the default adapter cache without an R2 bucket. Persistent incremental caching can be added later if needed. This may affect caching efficiency.

Cloudflare Workers Free currently allows 100,000 requests per day and 10 ms of CPU per request. Test server-rendered table pages under your account's plan; if they exceed the CPU allowance, use Workers Paid and redeploy. See [Workers limits](https://developers.cloudflare.com/workers/platform/limits/).

## References

- [OpenNext setup](https://opennext.js.org/cloudflare/get-started)
- [Environment variables](https://opennext.js.org/cloudflare/howtos/env-vars)
- [Cloudflare build settings](https://developers.cloudflare.com/workers/ci-cd/builds/configuration/)
