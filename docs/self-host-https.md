# Instagram from the web app needs https

Facebook Login (which Instagram posting, stats and Boost use) only sends the browser back to an `https` address, except `localhost`. So the web app has to be reached over https, and the server has to be told its address with `--public-url`. The address that goes into the Meta app is always:

    <public-url>/instagram/callback

Settings → Instagram shows it with a Copy button, and says so when the server is not on https.

## A. Tailscale (your own devices, no domain)

1. In the Tailscale admin console (login.tailscale.com/admin/dns) turn on **MagicDNS** and **HTTPS Certificates** for your tailnet. Without HTTPS Certificates the next step fails.
2. On the machine that runs Clipkit, with the server listening on 47830 (as an example):

       tailscale serve --bg --https=443 http://127.0.0.1:47830

   (Without `--bg` it stays in the terminal; `tailscale serve status` shows what is served, `tailscale serve --https=443 off` removes it.) The address is `https://<machine>.<tailnet>.ts.net`, for example `https://macmini.tail793269.ts.net`.
3. Start the server with it:

       clipkit-server --port 47830 --public-url https://macmini.tail793269.ts.net

4. In the Meta app, Facebook Login → Settings → Valid OAuth Redirect URIs, add exactly:

       https://macmini.tail793269.ts.net/instagram/callback

5. Open Clipkit at `https://macmini.tail793269.ts.net/` (with `?token=...` once if a token is needed). Settings → Instagram → Connect.

The address works only on devices signed in to your tailnet, which is what you want: Facebook's redirect is made by your own browser, so Facebook itself never needs to reach the server.

## B. A real domain with Caddy (automatic https)

1. Point a DNS record (`clip.example.com`) at the machine, and open ports 80 and 443 to it.
2. `Caddyfile`:

       clip.example.com {
           reverse_proxy 127.0.0.1:47830
       }

   Caddy gets and renews the certificate by itself and sends `X-Forwarded-Proto` and `X-Forwarded-Host`. It streams the event feed (`/api/events`) without buffering.
3. Start the server (it only listens on this machine, Caddy is the way in):

       clipkit-server --port 47830 --public-url https://clip.example.com

   Anyone who reaches that address needs the token: set `CLIPKIT_TOKEN`.
4. Valid OAuth Redirect URI in the Meta app:

       https://clip.example.com/instagram/callback

## C. This machine only (no https needed)

Facebook allows `http://localhost`. Run the server and the browser on the same machine:

    clipkit-server --port 47830

Open `http://localhost:47830/`. No `--public-url`. Valid OAuth Redirect URI in the Meta app:

    http://localhost:47830/instagram/callback

It does not work when the page is opened from another machine (Facebook would send the browser back to its own localhost); Clipkit refuses to start the login then and says so.

## `--public-url` or `--trust-proxy`?

`--public-url` is the one to use: the address is fixed, and nothing a request carries can change it. `--trust-proxy` (no `--public-url`) takes the address from `X-Forwarded-Host` / `X-Forwarded-Proto`, which is convenient behind a proxy that serves several names, but only safe when nothing but that proxy can reach the server (listen on `127.0.0.1`): otherwise anyone who can send those headers can choose where the login returns. It remembers the address of the last Instagram request, so keep to one address.

The server refuses to start an Instagram login when the address would be plain `http` on a name other than localhost, with a message that points here.
