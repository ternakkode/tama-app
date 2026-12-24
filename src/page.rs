use url::Url;

pub const ICON_PLACE: &str = if cfg!(target_os = "macos") {
    "menu bar"
} else {
    "tray"
};

const OPEN_COMPUTERS: &str = "Open &ldquo;Your computer&rdquo;";

const STYLE: &str = "\
:root{color-scheme:dark}\
*{box-sizing:border-box;margin:0}\
body{min-height:100dvh;display:flex;padding:12px;background:#121212;color:#ededed;\
font:14px/20px system-ui,sans-serif;-webkit-font-smoothing:antialiased}\
main{width:100%;max-width:480px;margin:auto;padding:20px;display:grid;gap:20px;border-radius:16px;background:#1b1b1b}\
svg{display:block;width:40px;height:40px}\
h1{font-size:22px;line-height:28px;font-weight:600;letter-spacing:-.02em;text-wrap:balance}\
p{color:#b9b9b9}\
ol{padding:0;list-style:none;border-radius:12px;background:#232323}\
li{padding:9px 16px;font-weight:500}\
li+li{border-top:1px solid #333}\
small{display:block;color:#989898;font-size:12px;line-height:16px;font-weight:400}\
a{display:block;padding:10px 16px;border-radius:8px;background:#ededed;color:#181818;\
font-weight:500;text-align:center;text-decoration:none}\
a:hover{background:#d6d6d6}\
a:focus-visible{outline:2px solid #ededed;outline-offset:2px}";

const MARK: &str = "<svg viewBox=\"0 0 32 32\" aria-hidden=\"true\">\
<rect width=\"32\" height=\"32\" rx=\"8\" fill=\"#232323\"/>\
<path fill=\"#ededed\" d=\"M7 8h18v4.5h-6.75V25h-4.5V12.5H7z\"/></svg>";

pub(crate) fn connected(computers: &Url) -> String {
    let steps = format!(
        "<ol>\
         <li>1. Sign in, if needed<small>From the T icon in the {ICON_PLACE}.</small></li>\
         <li>2. Choose a model<small>In your bot's settings, under &ldquo;On your computer&rdquo;.</small></li>\
         </ol>"
    );
    let link = link(computers, OPEN_COMPUTERS);
    page("This computer is connected", "", &format!("{steps}{link}"))
}

pub(crate) fn not_connected(computers: &Url) -> String {
    let text = "<p>Connect again from the Terbot app.</p>";
    let link = link(computers, OPEN_COMPUTERS);
    page(
        "This computer is not connected",
        "",
        &format!("{text}{link}"),
    )
}

pub(crate) fn forwarding(approval: &Url) -> String {
    let refresh = format!(
        "<meta http-equiv=\"refresh\" content=\"0;url={}\">",
        escaped(approval)
    );
    page("Opening Terbot", &refresh, &link(approval, "Continue"))
}

fn page(title: &str, head: &str, body: &str) -> String {
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width\">{head}\
         <title>{title}</title><style>{STYLE}</style></head>\
         <body><main>{MARK}<h1>{title}</h1>{body}</main></body></html>"
    )
}

fn link(page: &Url, text: &str) -> String {
    format!("<a href=\"{}\">{text}</a>", escaped(page))
}

fn escaped(page: &Url) -> String {
    page.as_str().replace('&', "&amp;")
}
