# Ferguson Livestock

The public website and stock-aware ordering experience for Ferguson Livestock, a family-run Murray Grey cattle farm in Snake Valley, Victoria.

[Visit the live site](https://fergusonlivestock.com.au) · [View the repository](https://github.com/DanielFerguson/ferguson-livestock)

![Murray Grey cattle at Ferguson Livestock](resources/images/cows-1.webp)

> **Live:** this Laravel for Rust app serves [fergusonlivestock.com.au](https://fergusonlivestock.com.au) from Laravel Cloud. It replaced the earlier Astro site, and every existing URL was kept.

## About the project

This project turns a small, periodic farm product release into a clear and dependable online buying experience. Customers can learn about the farm, compare beef boxes, add individual cuts, choose local delivery or farm pickup, and complete payment through Stripe.

I designed and built the site end to end, including the visual system, content structure, responsive storefront, checkout integration, and the stock-reservation workflow behind each order. The result combines the warmth and trust of a local farm brand with the safeguards expected from an ecommerce application.

## Highlights

- **Stock-aware ordering:** live availability is shared across beef boxes and individual cuts, including bundles (the 10 kg box is two 5 kg boxes; a 5 kg mince pack is ten 500 g packs) that use up their component's stock. Every page polls a one-second snapshot of the drop (about 1 KB of JavaScript, no framework), so counts, countdowns and sold-out states update without a reload, and the order form trims a customer's choices, saying what changed, the moment stock runs out.
- **Safe checkout reservations:** a single database transaction reserves every cart item together, preventing partial reservations and overselling during limited drops.
- **Resilient stock recovery:** cancelled and expired Stripe sessions release reserved stock exactly once, webhooks are stored and de-duplicated by event ID, and a scheduled sweep settles any checkout whose webhook is late or lost. A concurrency test races twenty buyers for the last five boxes.
- **Orders admin:** paid orders with a printable delivery run sorted by suburb, a CSV export, bulk "mark fulfilled", and a log of every Stripe event with a retry button.
- **Flexible fulfilment:** customers can select paid delivery across the Ballarat region or free farm pickup, with the correct options passed into Stripe Checkout.
- **Drop-based sales:** releases are set up in the admin with their own prices, stock and delivery days, scheduled in Melbourne time, and checked automatically ten minutes before opening (Stripe prices, stock, delivery and webhooks).
- **Wait list and SMS:** sign-ups are stored in the app with evidence of consent. Drop announcements are written, previewed (length, recipients and cost), scheduled and sent by text from the admin, replies show up as conversations you can answer from the admin, and anyone who replies STOP is opted out straight away.
- **Search-ready publishing:** canonical URLs, sitemap generation, structured data, social metadata, and intentionally excluded confirmation routes are built in.
- **Accessible, responsive UI:** semantic page structure, descriptive image text, mobile navigation, and clear sold-out and extras-only states support the full purchase journey.

## How it works

```text
Customer builds an order on the live order page
        │
        ▼
Laravel checks the drop is open and validates the order
        │
        ▼
One Postgres transaction reserves every item (or none)
        │
        ▼
Stripe Checkout processes payment
        │
        ├── paid            → order confirmed; confirmation emails sent
        ├── payment pending → stock stays held until the bank payment settles
        ├── expired/failed  → reservation released, exactly once
        └── refunded        → refund recorded; stock is adjusted by hand
```

Stripe webhooks are stored and de-duplicated by event ID, and a scheduled sweep reconciles any checkout whose webhook is late or missing, so abandoned carts never hold limited stock indefinitely.

## Technology

| Area | Tools |
| --- | --- |
| Framework | Laravel for Rust (`laravel-rust` 0.1.4, Rust edition 2024) |
| Front end | Tera templates for the storefront, Inertia v3 + React 19 + TypeScript for the admin, Tailwind CSS 4 and Vite (Vite Plus), with self-hosted fonts |
| Database, cache and queue | Postgres and Redis |
| Admin | Inertia + React admin with WebAuthn passkeys, recovery codes, Web Push notifications and an MCP server |
| Payments | Stripe Checkout and signed webhooks |
| Wait list and SMS | Built-in subscriber list, conversations and broadcasts, sent through Twilio with signed webhooks |
| Tests and static analysis | Rust integration & concurrency tests (`cargo test`), Playwright E2E tests, Clippy, rustfmt, TypeScript (`tsc`) and Vite Plus (`vp check`) |
| Social image | Satori, Resvg and Sharp |
| Hosting | Laravel Cloud (Sydney) |

## Local development

### Prerequisites

- Rust toolchain (`rust-version = "1.99"`, with `clippy` and `rustfmt`) and the `laravel` CLI (or `cargo run --`)
- Node 24 and npm
- Postgres and Redis (`psql` CLI is also used by the E2E helpers)

### Setup

```sh
git clone https://github.com/DanielFerguson/ferguson-livestock.git
cd ferguson-livestock
npm install
cp .env.example .env
cargo run -- key:generate
createdb ferguson_livestock && createdb ferguson_livestock_testing
cargo run -- migrate --seed
npm run dev
```

`npm run dev` builds the responsive images and starts the Rust HTTP server, queue worker and Vite dev server together. The site is available at `http://localhost:8000`.

`.env.example` is set up for local Postgres (user `root`, no password) and Redis. In `local`, seeding adds the products, the admin user (for `SHOP_ADMIN_EMAIL`) and an open demo drop. Mail goes to the log. Stripe keys are only needed for the admin's price checks, and Twilio credentials only for sending real texts (the tests use fakes for both). Use test-mode keys locally and never commit a populated `.env` file.

### Admin

The admin lives at `http://localhost:8000/admin`. Set `SHOP_ADMIN_EMAIL` in `.env`, then create or update that user:

```sh
cargo run -- admin:enroll --recovery-codes
```

Only the `SHOP_ADMIN_EMAIL` account can sign in, verified with a WebAuthn passkey or single-use recovery code.

## Commands

| Command | Purpose |
| --- | --- |
| `npm run dev` | Build responsive images and start the Rust server, queue worker and Vite dev server |
| `npm run build` | Build the responsive images, then the production CSS, JS and fonts |
| `npm run images` | Regenerate the AVIF/WebP variants in `resources/images/generated/` from `resources/images/variants.json` |
| `cargo test` | Run the Rust unit, feature and concurrency tests |
| `npx playwright test` | Run the Playwright E2E tests; needs `npm run build` and `npx playwright install chromium` first |
| `cargo clippy --all-targets` | Lint Rust code |
| `cargo fmt` | Format Rust code |
| `npm run types:check` | Typecheck TypeScript |
| `npm run check` | Lint and format-check frontend and E2E files with Vite Plus |
| `npm run og-image` | Regenerate `public/og-image.jpg` (pass `-- <path>` to preview elsewhere) |

CI runs `cargo fmt --check`, `cargo clippy`, `npm run types:check`, `npx vp check`, `cargo test` against Postgres 18 and Redis 7, and the Playwright E2E tests + `site:check` on every pull request.

## Project structure

```text
src/                  Rust application code (app config, handlers, models, actions, jobs, workflows, MCP)
src/config/           Application configuration structs, business facts and starting product catalogue
src/routes/           Web, API, channel and MCP route definitions
database/             SQL migrations, schema snapshots and seeders
resources/views/      Tera layouts, components, mail, sitemaps and public storefront pages
resources/js/         Inertia React admin pages, components, layouts and storefront scripts
resources/css/        Tailwind CSS 4 entry points (app.css, admin.css) and design tokens
resources/fonts/      Self-hosted fonts (SIL Open Font License)
resources/images/     Source photography, logo and variants.json (generated/ is built)
tests/                Rust integration, feature and concurrency tests
e2e/                  Playwright browser end-to-end tests and helpers
scripts/              Responsive image and social image generation
docs/                 Product decisions, implementation plans and source facts
public/               Icons, social artwork and crawler configuration
```

Commercial facts and sensitive marketing claims are deliberately centralised in [`docs/content/business-facts.md`](docs/content/business-facts.md), while product contents are managed in the admin, and prices, stock and the delivery fee are set per drop. This reduces the chance of stale claims being repeated across pages, metadata, and structured data.

## Design direction

The visual identity is intentionally **premium without pretence**: editorial typography and rich farm photography create a confident presentation, while plain language, visible pricing, freezer guidance, and an explicit delivery process keep the experience practical. The site is designed to feel like buying directly from a real local family—not from an anonymous national retailer.

## Author

Designed and developed by [Daniel Ferguson](https://github.com/DanielFerguson) for Ferguson Livestock.
