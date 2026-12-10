# Browser

One Ubuntu machine whose whole screen is a web browser: the world a hosted browser session
runs in ([the browser API](../../docs/browser.md)).

The machine has no desktop. Its definition names no `desktop_themes` entry for it, and a
session granted `browser.v1`, `keyboard.v1` and `pointer.v1` without `application.v1` gets
the browser-only presentation: the page fills the frame edge to edge, as a fullscreen
kiosk browser shows it, with no panel, dock, window frame, tab strip or address bar. The
address bar is left out on purpose: the caller sends the browser to a page with
`browser.v1 navigate`, and a screenshot is the page alone, as a headless browser's is.

It does not join the simulated internet (`internet: false`). Every name it does not define
is a real host, and its gateway admits any of them on ports 80 and 443 from the machine.
The one name it defines is `start.internal`, the page a session shows before it is sent
anywhere.

`world.json` is generated from `world.yml`:

    cargo run -p cw-blueprint --bin cw-world -- build worlds/browser/world.yml

It is tested by `cargo test -p computerworld-pro --test browser_kiosk`: the frame is the page
to every corner, and the `document.v1` channel reads the page as its script left it.
