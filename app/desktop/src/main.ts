import { mount } from "svelte";
import { invoke } from "@tauri-apps/api/core";
import App from "./App.svelte";
import "./styles/app.css";

// Disable pinch zoom in the webview: trackpad pinches arrive as
// gesture events (WebKit) or ctrl+wheel (Chromium/WebKitGTK), and
// two-finger touch drags as multi-touch moves. Zooming is done with
// in-app controls (e.g. the PDF/image magnifiers), never the page.
// DOM preventDefault alone is not enough on Linux/WebKitGTK, where
// the GTK widget applies page zoom itself; reset_webview_zoom snaps
// the native zoom back to 100% whenever a pinch intent is seen
// (throttled — a pinch streams many ticks).
let lastZoomResetAt = 0;
function resetNativeZoom(force = false) {
	const now = performance.now();
	if (!force && now - lastZoomResetAt < 50) return;
	lastZoomResetAt = now;
	void invoke("reset_webview_zoom").catch(() => {});
}
for (const type of ["gesturestart", "gesturechange"] as const) {
	window.addEventListener(
		type,
		(event) => {
			event.preventDefault();
			resetNativeZoom();
		},
		{ passive: false },
	);
}
window.addEventListener("gestureend", (event) => {
	event.preventDefault();
	resetNativeZoom(true);
}, { passive: false });
window.addEventListener(
	"wheel",
	(event) => {
		if (event.ctrlKey) {
			event.preventDefault();
			resetNativeZoom();
		}
	},
	{ passive: false, capture: true },
);
window.addEventListener(
	"touchmove",
	(event) => {
		if (event.touches.length > 1) {
			event.preventDefault();
			resetNativeZoom();
		}
	},
	{ passive: false },
);

const target = document.getElementById("app");
if (!target) throw new Error("#app element missing");

mount(App, { target });
