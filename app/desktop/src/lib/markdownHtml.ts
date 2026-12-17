import { marked } from "marked";
import DOMPurify from "dompurify";

// External links in rendered Markdown open in the system browser with
// rel protection, never in a new app window. Registered once, lazily,
// on first use (DOMPurify hooks are global to the sanitizer).
let linkHookInstalled = false;
function installLinkHook() {
	if (linkHookInstalled) return;
	linkHookInstalled = true;
	DOMPurify.addHook("afterSanitizeAttributes", (node) => {
		if (node.tagName === "A") {
			node.setAttribute("target", "_blank");
			node.setAttribute("rel", "noopener noreferrer");
		}
	});
}

/** Render Markdown to sanitized HTML. DOMPurify is the security
 *  boundary between untrusted documents and the webview. */
export function renderMarkdownHtml(text: string): string {
	installLinkHook();
	const rendered = marked.parse(text, { async: false }) as string;
	return DOMPurify.sanitize(rendered);
}
