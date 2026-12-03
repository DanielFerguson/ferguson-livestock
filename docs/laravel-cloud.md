# Laravel Cloud setup

How the Laravel for Rust app is hosted. `docs/switch-over.md` records how the `production` environment was set up and the site moved onto it.

## Application

- Create one Laravel Cloud application from `DanielFerguson/ferguson-livestock`, in **Asia Pacific (Sydney)**. Keep every resource in the same region.
- Plan: **Growth** (Starter only allows one replica).

## `staging` environment

Tracks `laravel-rust` (or `main` once merged) and uses Stripe **test** keys.

| Setting | Value |
| --- | --- |
| Branch | `laravel-rust` (or `main`) |
| Runtime | Rust (Laravel for Rust) + Node 24 (for Vite Plus frontend assets) |
| Compute | Flex 1 GiB, 1 replica, sleep allowed |
| Scheduler | On |
| Build commands | `npm ci`<br>`npm run build`<br>`cargo build --release` |
| Deploy commands | `./target/release/ferguson-livestock migrate --force`<br>`./target/release/ferguson-livestock cache:clear` |

Resources to attach:

- **Laravel Serverless Postgres 18**, 0.25–1 CU, sleep allowed. Point the app at the **pooler** host (the host name with `-pooler`) if Cloud injects the direct host.
- **Laravel Valkey**, Flex 250 MB.
- **Managed queue** (Flex). Cloud sets `QUEUE_CONNECTION=cloud` (backed by SQS via the `sqs` feature already enabled in `Cargo.toml`). Don't use queue clusters — they shut down on 2026-09-30.

Environment variables to set yourself (Cloud injects the database, Valkey and queue credentials):

```dotenv
APP_ENV=staging
APP_DEBUG=false
APP_URL=https://<staging-host>
CACHE_STORE=redis
SESSION_DRIVER=redis
WORKFLOW_STORE=database
SHOP_ADMIN_EMAIL=<the admin's email>
STRIPE_SECRET=sk_test_...
STRIPE_WEBHOOK_SECRET=whsec_...
MAIL_MAILER=resend
RESEND_API_KEY=re_...
MAIL_FROM_ADDRESS=orders@fergusonlivestock.com.au
SHOP_ADMIN_PHONE=+614...
TWILIO_ACCOUNT_SID=AC...
TWILIO_AUTH_TOKEN=...
TWILIO_FROM_NUMBER=+614...
TURNSTILE_SITE_KEY=0x...
TURNSTILE_SECRET_KEY=0x...
INERTIA_SSR=false
```

Optional OpenTelemetry tracing (if exporting traces to an OTLP collector):

```dotenv
OTEL_EXPORTER_OTLP_TRACES_ENDPOINT=https://...
OTEL_EXPORTER_OTLP_TRACES_HEADERS=authorization=Bearer ...
```

The Turnstile keys turn on Cloudflare's bot check on the order and wait-list forms. Without both, the check quietly lets everyone through, and each drop's pre-flight check reports it. Create the widget in Cloudflare's Turnstile settings and add every hostname that serves the forms (www, the apex, and the staging host).

The response cache uses `CACHE_STORE` (`MarketingResponseCache`), so every replica shares the cached marketing pages. The deploy command clears the cache, so a deploy never serves stale pages.

Leave the `META_*` variables unset on staging, so tests there never count as ad results. In production, `META_PIXEL_ID` (the dataset ID in Meta Events Manager) turns on the browser pixel, and `META_CONVERSIONS_API_TOKEN` (generated in the dataset's settings) also reports wait-list sign-ups, checkouts and purchases from the server. To check events before they count, set `META_TEST_EVENT_CODE` to the code on Events Manager's Test Events tab, redeploy, and remove it once events show up there. The pixel is in the cached pages, so changing the pixel ID needs a redeploy, which clears the cache.

`APP_URL` must be the environment's own address: the drop pre-flight check looks for a Stripe webhook endpoint at `APP_URL/api/webhooks/stripe`. `SHOP_URL` stays the main address, `https://fergusonlivestock.com.au` (no www), everywhere. Laravel Cloud's domain settings redirect www to it.

Resend sends from the verified `fergusonlivestock.com.au` domain, and the API key is restricted to it, so `MAIL_FROM_ADDRESS` must be an address on that domain. The `send` record Resend asks for is where bounces go, not an address to send from: Resend refuses mail from `send.fergusonlivestock.com.au`. Until the domain is verified, pre-flight emails fail and the result is only shown in the admin.

`APP_ENV=staging` matters: `PreventIndexingOutsideProduction` sends every non-production response with `X-Robots-Tag: noindex, nofollow`, because staging pages carry the production canonical URLs.

## First deploy of each environment

Run these once from the environment's **Commands** tab (using `./target/release/ferguson-livestock` or `laravel` if on PATH):

```sh
./target/release/ferguson-livestock db:seed products --force
./target/release/ferguson-livestock admin:enroll --email=<SHOP_ADMIN_EMAIL> --name="Daniel Ferguson" --password=<generated password> --recovery-codes
```

The command runner isn’t interactive, so the password goes on the command line: generate it in your password manager. `admin:enroll` prints 8 single-use recovery codes once — save them in your password manager.

The `products` seeder adds the boxes, extras, bundles (the 10kg box and the mince packs, each made of another product's stock) and delivery fee without prices; each drop sets its own. Re-running it doesn't overwrite edits made in the admin.

Then sign in at `/admin`. Outside `APP_ENV=local`, signing in prompts you for a passkey or one of your recovery codes (`RequirePasskey`). Once signed in, open **Passkeys** in the admin sidebar to enrol Face ID, Touch ID, or a hardware security key on each device you use. Only the `SHOP_ADMIN_EMAIL` account can sign in, even if other users exist.

The scheduler and the managed queue must both stay on. Delayed jobs and durable workflows on the queue/database do the exact timing:

- 10 minutes before a published drop opens, its pre-flight check runs, then emails the admin and adds a notification in the admin.
- When a checkout's payment page closes, the order is settled, so a lost webhook never leaves stock held.
- At a broadcast's scheduled time, it starts.

The scheduler (`src/console/mod.rs`) runs `drops:preflight`, `sms:send-scheduled` and `orders:sweep` once an hour (`on_one_runner`, `without_overlapping`), plus `queue:flush --hours=720` daily. They time the jobs for anything due within the hour, and catch up on any job that went missing. They don't run every minute, because Laravel Cloud wakes the app, database and cache for every scheduled run, and they would never get to sleep.

## Stripe

In the Stripe dashboard (test mode for staging, live mode for production):

1. **Webhook endpoint** at `https://<host>/api/webhooks/stripe`, on API version `2026-08-26.dahlia`, sending these events:
   - `checkout.session.completed`
   - `checkout.session.expired`
   - `checkout.session.async_payment_succeeded`
   - `checkout.session.async_payment_failed`
   - `charge.refunded`

   Put its signing secret in `STRIPE_WEBHOOK_SECRET`. Each drop's pre-flight check confirms the endpoint exists and sends all five.
2. **Prices:** each drop item needs a one-time AUD price. Paste its ID into the drop form, which checks it against Stripe.
3. **Payment methods:** cards work with nothing else set up. If a bank debit such as BECS is turned on, those orders show as "Payment clearing" and keep their stock held until Stripe says the payment cleared or failed.

Checkout sends customers to Stripe's payment page for 31 minutes (Stripe's minimum is 30). If they leave, the stock goes back on sale when Stripe closes the page, or straight away if they press Stripe's back link. Refunds are recorded on the order but never restock: adjust the drop's stock by hand if you want to sell the items again.

Emails go through Resend when an order is paid: a confirmation to the customer (replies go to the farm's address) and a new-order email to the farm.

Outside `production`, `local`, and `testing` (such as on `staging`), every email goes to the farm's address (`shop::EMAIL` in `src/config/shop.rs`, enforced by `src/mail/in_house.rs`) instead of whoever it was written to. Staging takes free test-mode orders, so without this anyone who found it could send "your order is paid" emails from the shop's domain to any address.

## Drop day

Every page polls `/api/drop` for live stock: every couple of seconds while a drop is live or about to open, every 30 seconds while one is scheduled, and not at all otherwise or in background tabs. The feed is built at most once a second and rebuilt straight after any stock change, and it may be cached by Cloudflare for a second too. `SHOP_DROP_POLL_MS` changes the polling interval (default 2000).

### A week before

- **Run the checks:** `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm run build`, and `npx playwright test` pass, and `./target/release/ferguson-livestock site:check https://fergusonlivestock.com.au` passes every check.
- **Look at what's waiting:** Stripe Events in the admin shows nothing under "Not done", and failed jobs (`queue:failed` or the Laravel Cloud dashboard) are empty. The pre-flight check reports any failed jobs too.
- **Resend:** the free plan sends 100 emails a day and each order sends two, so upgrade before a drop that could pass about 49 orders.
- **Twilio:** the account is on a paid plan with credit, and **Send a test to me** on a draft broadcast reaches your phone.
- **Backups:** the database keeps point-in-time history (see "Backups" below). Take a manual snapshot the day before.
- **Spending alert:** set it above what a drop month costs, so the alert still means something.

### The day before

1. Create the drop, add its Stripe prices, and publish it. Run **Run pre-flight check** from the drop's page. It checks stock, delivery, prices, the Stripe webhook, the bot check, email, texts, the queue, the cache, failed jobs, debug mode and the live Stripe key. Fix everything it lists. It also runs by itself ten minutes before the drop opens, and emails you the result.
2. Announce the date by text with **Announce by text** on the drop, if you haven't.
3. Raise the app's minimum replicas in Laravel Cloud (Growth plan autoscaling isn't scheduled), and stop the database sleeping while the drop is on: set its idle time (`suspend_seconds`) to 0, or raise its minimum compute above 0.25. A cold database adds seconds to the first orders.

### While the drop is open

- Watch the dashboard's current-drop table, which refreshes every five seconds.
- Texts from customers arrive under Texts → Conversations. Answer them, flag the ones you need to come back to, and tick Done when you're finished.
- An email titled "A background job failed" means an order email or a Stripe event didn't go through. It arrives at most once every 15 minutes. Check Stripe Events and the failed jobs.

### To pause a drop

Press **Close now** on the drop. The order page shows the closed message straight away and nobody can start a checkout. Orders already at Stripe's payment page can still finish, and anyone who leaves has their stock put back.

### After the drop

1. Put the minimum replicas, the database sleep setting and the monitoring back to normal to save money.
2. Reconcile: the number of paid orders in the admin should match the successful payments in Stripe's dashboard for the drop. A difference means an unprocessed event, so open Stripe Events.
3. Check Texts → Conversations has nothing unanswered.

### Backups

The production database keeps **7 days** of point-in-time history, so it can be restored to any moment in the last week. To restore, use Laravel Cloud's database settings to create a restore at the chosen time. It creates a new database, which you then attach to the environment. If the data is lost beyond that, orders can be rebuilt from Stripe's dashboard (each payment carries the order's reference). The subscribers' consent records exist only in this database, so take a manual snapshot before any risky change.

### Load test

`k6 run -e BASE_URL=https://fergusonlivestock.com.au scripts/load/drop-day.js` runs visitors polling the feed. There's no separate staging site, so this runs against the live one: lower the numbers first (edit the stages at the top of the script) and run it off-peak, never during a drop. It fails if more than 1% of requests fail or the feed's 95th percentile goes over 300 ms. It doesn't start checkouts (see the script's notes).

**Cloudflare rate limit:** the `fergusonlivestock.com.au` zone in Cloudflare (Free plan) proxies the site, and has one rate limiting rule, "Wait-list and order form submissions per visitor". An IP address that sends more than 60 requests in 10 seconds to `/waitlist` or `/checkout` (the order form submission) is blocked from those paths for 10 seconds. Page loads, the stock feed and the Stripe and Twilio webhooks aren't counted. If customers say the order form stops responding during a drop, look for blocks under Security → Analytics in Cloudflare before raising the limit.

**Visitors' IP addresses:** checkout limits tries per IP address, so the app must see each visitor's own address, not a proxy's, and not one the visitor made up. `trust_proxies(["*"])` in `src/app.rs` is right on Laravel Cloud, because its edge replaces any `X-Forwarded-For` a visitor sends.

Check again on a new environment, or if the domain's Cloudflare proxying changes:

1. Join the wait list from your phone, then check the subscriber's IP address in the admin matches your phone's. If it shows the same address for everyone, the app trusts too few proxies.
2. With `curl`, load the home page (keeping its cookies) and post its wait-list form empty, with just the `_token`, twice: once plainly, then with the header `X-Forwarded-For: 198.51.100.23` (a documentation address nobody uses). Nothing is saved, because the form fails validation. Look at the admin/logs to confirm the rate-limit bucket tracked your real IP rather than the spoofed header.

## Twilio (wait-list texts)

Texts go out from one Australian 04xx number, so people can reply. The number is **+61 485 048 980**, bought on 28 October 2026 on the live Twilio account (not the test credentials), under the approved Australia Mobile Business regulatory bundle "FLC Compliance Registration". It costs about US$8.25 a month, plus about US$0.05 per text segment sent and US$0.0075 per reply received.

To set up a number the same way:

1. Under the number's **Messaging configuration**, set **A message comes in** to a webhook, `https://<host>/api/webhooks/twilio/inbound`, method **POST**. Delivery reports need no setup: each text asks Twilio to report to `/api/webhooks/twilio/status`.
2. Under Messaging → Settings → **Geo permissions**, allow Australia.
3. Leave the number out of any Messaging Service: the app sends from the number directly (`TWILIO_FROM_NUMBER`), and Twilio's Advanced Opt-Out is a Messaging Service setting, so it doesn't apply. The app keeps its own opt-out list, which stops texts to anyone who replied STOP, and also opts people out when Twilio reports error 21610.
4. Set `TWILIO_ACCOUNT_SID` (the live one), `TWILIO_AUTH_TOKEN` and `TWILIO_FROM_NUMBER` in the environment, and redeploy.

Both webhooks check Twilio's signature against `TWILIO_AUTH_TOKEN` and the address Twilio called, so the console must use the environment's own address (the same as `APP_URL`). Unsigned requests get a 403.

Twilio's test credentials don't send texts or call webhooks, so any other environment would have to use the real account too. Use **Send a test to me** (which texts `SHOP_ADMIN_PHONE`) before sending a broadcast.

There's one number, so replies go to whichever environment its incoming-message webhook points at. It points at production, which records customers' STOP and START replies. Don't point it anywhere else.

`TWILIO_AUTH_TOKEN` is also the key the app uses to check Twilio's signatures, so anyone who reads it can forge replies to production. Keep it out of anywhere less trusted than production, such as preview environments.

**Push notifications for new texts:** `VAPID_PUBLIC_KEY` and `VAPID_PRIVATE_KEY` sign the pushes the admin app on the owner's phone gets for each new text. Generate a P-256 VAPID keypair once (e.g. `npx web-push generate-vapid-keys --json`) and set both in production. Never change them: a new pair cuts off every phone signed up with the old one. Staging doesn't need them, since replies only reach production. Set both or neither: until both are there, the admin treats notifications as not set up, and Conversations says so instead of offering to turn them on. To install the app on the phone: open the admin in Safari, then Share → Add to Home Screen. Open it from the home screen, sign in with your passkey, and tap **Turn on notifications** in Conversations. If the browser sends invalid keys, the sign-up is refused and logged. Every admin page warns while no phone is signed up, and the admin is emailed, at most once a day, if Apple reports the last phone gone.

The app sends a broadcast one text at a time from the queue, and Twilio queues them and sends them at the number's rate. A big list can take several minutes to go out, so schedule a drop announcement a few minutes before the drop opens.

**Klaviyo import (once, at the switch-over):** in Klaviyo, export the SMS list with the phone number, first name, postcode, SMS consent and SMS consent timestamp. Then use **Subscribers → Import from Klaviyo**.

## Preview environments

The repository is public, so anyone can open a pull request, and a preview environment builds and runs that pull request's code with whatever variables it's given. Don't give previews staging's live credentials. A pull request's code could read them and send texts or email from the shop's accounts, or forge Twilio replies to production.

If you enable previews for pull requests into `main`, give them their own variables:

```dotenv
APP_ENV=staging
APP_DEBUG=false
CACHE_STORE=redis
SESSION_DRIVER=redis
WORKFLOW_STORE=database
SHOP_ADMIN_EMAIL=<the admin's email>
STRIPE_SECRET=sk_test_...
MAIL_MAILER=log
INERTIA_SSR=false
```

That's no `RESEND_API_KEY`, no `TWILIO_*` and no live keys of any kind. Mail is written to the log, texts can't be sent, and the Twilio webhooks refuse every request. If Cloud lets you, only create previews for branches pushed to this repository, not forks. **Turn off the WebSocket cluster Cloud creates by default**: the site doesn't use WebSockets.

## Checks after the first deploy

`./target/release/ferguson-livestock site:check https://<host> --staging` checks every page, redirect, header, the sitemap and the live stock feed (drop `--staging` for production). For a quick look by hand:

```sh
curl -sI https://<staging-host>/ | grep -iE 'x-robots-tag|strict-transport|x-frame'
curl -sI https://<staging-host>/our-story/ | grep -iE '^(HTTP|location)'
curl -s https://<staging-host>/up
curl -sI https://<staging-host>/admin/login | grep -i x-robots-tag
```

Expect `noindex, nofollow`, the security headers, a `301` to `/our-story`, a healthy `/up`, and `noindex` on the admin.
