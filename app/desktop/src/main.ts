import { mount } from "svelte";
import App from "./App.svelte";
import "./styles/app.css";

// Disable pinch zoom in the webview: trackpad pinches arrive as
// gesture events (WebKit) or ctrl+wheel (Chromium/WebKitGTK), and
// two-finger touch drags as multi-touch moves. Zooming is done with
// in-app controls (e.g. the PDF/image magnifiers), never the page.
for (const type of ["gesturestart", "gesturechange", "gestureend"] as const) {
	window.addEventListener(type, (event) => event.preventDefault(), { passive: false });
}
window.addEventListener(
	"wheel",
	(event) => {
		if (event.ctrlKey) event.preventDefault();
	},
	{ passive: false, capture: true },
);
window.addEventListener(
	"touchmove",
	(event) => {
		if (event.touches.length > 1) event.preventDefault();
	},
	{ passive: false },
);

const target = document.getElementById("app");
if (!target) throw new Error("#app element missing");

mount(App, { target });
