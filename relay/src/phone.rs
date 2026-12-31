use axum::Router;
use axum::http::header;
use axum::routing::get;

use super::App;

// Keep the cascade order and a single render-blocking request.
const STYLES: &str = concat!(
    include_str!("../../phone/src/styles/base.css"),
    "\n",
    include_str!("../../phone/src/styles/list.css"),
    "\n",
    include_str!("../../phone/src/styles/messages.css"),
    "\n",
    include_str!("../../phone/src/styles/markdown.css"),
    "\n",
    include_str!("../../phone/src/styles/composer.css"),
    "\n",
    include_str!("../../phone/src/styles/details.css"),
    "\n",
    include_str!("../../phone/src/styles/overlays.css"),
);

// Use the same paths for the relay routes and the worker's offline shell.
macro_rules! scripts {
    ($($path:literal),+ $(,)?) => {{
        const JS: &str = "text/javascript; charset=utf-8";
        const WORKER: &str = concat!(
            include_str!("../../phone/src/sw.js"),
            "\nconst SCRIPTS = [", $(stringify!($path), ",",)+ "];\n",
        );
        &[
            $(($path, JS, include_bytes!(concat!("../../phone/src", $path))),)+
            ("/sw.js", JS, WORKER.as_bytes()),
        ]
    }};
}

const SCRIPTS: &[(&str, &str, &[u8])] = scripts!(
    "/app.js",
    "/chat/asr.js",
    "/chat/completions.js",
    "/chat/composer.js",
    "/chat/details.js",
    "/chat/dictation.js",
    "/chat/markdown.js",
    "/chat/messages.js",
    "/chat/model-picker.js",
    "/chat/pcm.js",
    "/chat/prompt.js",
    "/chat/queue.js",
    "/chat/view.js",
    "/data/models.js",
    "/data/store.js",
    "/data/transport.js",
    "/generated/file-icons.js",
    "/generated/provider-marks.js",
    "/navigation.js",
    "/screens/auth.js",
    "/screens/chats.js",
    "/screens/settings.js",
    "/seal.js",
    "/ui/components.js",
    "/ui/icons.js",
    "/vendor/hljs.js",
);

const ASSETS: &[(&str, &str, &[u8])] = &[
    (
        "/",
        "text/html; charset=utf-8",
        include_bytes!("../../phone/src/index.html"),
    ),
    ("/app.css", "text/css; charset=utf-8", STYLES.as_bytes()),
    (
        "/manifest.webmanifest",
        "application/manifest+json",
        include_bytes!("../../phone/src/manifest.webmanifest"),
    ),
    (
        "/icon.svg",
        "image/svg+xml",
        include_bytes!("../../phone/src/icons/icon.svg"),
    ),
    (
        "/icon-192.png",
        "image/png",
        include_bytes!("../../phone/src/icons/icon-192.png"),
    ),
    (
        "/icon-512.png",
        "image/png",
        include_bytes!("../../phone/src/icons/icon-512.png"),
    ),
    (
        "/icon-maskable.png",
        "image/png",
        include_bytes!("../../phone/src/icons/icon-maskable.png"),
    ),
    (
        "/badge.png",
        "image/png",
        include_bytes!("../../phone/src/icons/badge.png"),
    ),
];

pub fn router() -> Router<App> {
    let mut router = Router::new();
    for &(path, mime, bytes) in ASSETS.iter().chain(SCRIPTS) {
        router = router.route(
            path,
            get(move || async move {
                (
                    [
                        (header::CONTENT_TYPE, mime),
                        (header::CACHE_CONTROL, "no-cache"),
                    ],
                    bytes,
                )
            }),
        );
    }
    router
}
