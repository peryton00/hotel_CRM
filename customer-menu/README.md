# Customer menu

Next.js customer ordering site deployed to Cloudflare Workers with OpenNext.

See [the deployment guide](../docs/CLOUDFLARE_DEPLOYMENT.md) for GitHub setup, variables, Render CORS, domains and CRM QR links.

Run npm ci, copy .env.example to .env.local, fill in project values, then run npm run dev. The local menu opens at http://localhost:3002.

| Command | Purpose |
|---|---|
| npm run dev | Local Next.js server |
| npm run typecheck | TypeScript validation |
| npm run build:cloudflare | Build the Worker and assets |
| npm run preview:cloudflare | Build and preview in Workers |
| npm run deploy:cloudflare | Deploy the previously built output |

Use Node.js 22.19 or later. The deployment guide uses Node.js 24.14.0.
