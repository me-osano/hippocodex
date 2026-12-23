<script lang="ts">
	import Icon from "../shared/Icons.svelte";
	import FocusModeButton from "../shared/FocusModeButton.svelte";
	import MagnificationPill from "./MagnificationPill.svelte";
	import Tooltip from "../shared/Tooltip.svelte";
	import TooltipButton from "../shared/TooltipButton.svelte";
	import type {
		ChartModel,
		Fill,
		LineStyle,
		PresentationModel,
		PresentationSlide,
		SlideElement,
		TextBody,
		TextRun,
	} from "../../lib/api";

	interface PresentationViewProps {
		model: PresentationModel;
		title: string;
		/** 0-based slide to scroll to on open (search-hit provenance). */
		initialPage?: number | null;
		inSplit?: boolean;
		focusMode?: boolean;
		onToggleFocusMode?: () => void;
		onClose?: () => void;
	}

	let {
		model,
		title,
		initialPage = null,
		inSplit = false,
		focusMode = false,
		onToggleFocusMode,
		onClose,
	}: PresentationViewProps = $props();

	let current = $state(0);
	let query = $state("");
	let showNotes = $state(false);
	let showRail = $state(true);
	let scrollRaf = 0;
	let scrollGuardUntil = 0;
	let presenting = $state(false);
	let showIndex = $state(0);
	let presenterView = $state(false);
	let elapsedSec = $state(0);
	let showEl = $state<HTMLDivElement | null>(null);
	let zoom = $state(1);
	let fit = $state(true);
	let stageW = $state(0);
	let stageH = $state(0);
	let winW = $state(0);
	let winH = $state(0);
	let stageEl = $state<HTMLDivElement | null>(null);
	let railEl = $state<HTMLElement | null>(null);

	// Reset navigation whenever a different deck is shown.
	$effect(() => {
		void model;
		current = 0;
		query = "";
		showNotes = false;
		presenting = false;
		appliedInitialPage = false;
		stageEl?.scrollTo(0, 0);
		fit = true;
		zoom = 1;
	});

	// Jump to the search-hit slide once per deck mount.
	let appliedInitialPage = false;
	$effect(() => {
		if (appliedInitialPage || initialPage == null) return;
		appliedInitialPage = true;
		goTo(initialPage);
	});

	const slides = $derived(model.slides);
	const fitZoom = $derived.by(() => {
		if (!stageW || !model.width) return 1;
		return Math.min((stageW - 48) / model.width, 1.5);
	});
	const thumbW = 152;
	const effZoom = $derived(fit ? fitZoom : zoom);

	// Magnification pill presets (shared menu across viewers).
	const ZOOM_PRESETS = [50, 75, 100, 125, 150, 175, 200];
	const zoomCurrent = $derived(
		fit
			? "fit-width"
			: ZOOM_PRESETS.includes(Math.round(effZoom * 100))
				? String(Math.round(effZoom * 100))
				: "",
	);
	function stepZoom(factor: number) {
		const base = effZoom;
		fit = false;
		zoom = Math.min(2.5, Math.max(0.25, base * factor));
	}
	function applyZoom(key: string) {
		if (key === "fit-width" || key === "automatic") {
			fit = true;
		} else if (key === "fit-page") {
			fit = false;
			const z = stageH > 0 ? (stageH - 48) / model.height : 0;
			zoom = z > 0 ? Math.min(2.5, Math.max(0.25, z)) : 1;
		} else {
			const pct = Number(key);
			if (Number.isFinite(pct) && pct > 0) {
				fit = false;
				zoom = pct / 100;
			}
		}
	}
	const showScale = $derived.by(() => {
		if (!winW || !winH || !model.width) return 1;
		return Math.min(winW / model.width, winH / model.height) * 0.96;
	});
	const presenterScale = $derived.by(() => {
		if (!winW || !winH || !model.width) return 1;
		return Math.min((winW * 0.64) / model.width, (winH * 0.76) / model.height);
	});
	const nextScale = $derived.by(() => {
		if (!winW || !winH || !model.width) return 1;
		return Math.min((winW * 0.3) / model.width, (winH * 0.34) / model.height);
	});
	const visibleSlides = $derived.by(() => {
		const vis = slides.map((s, i) => i).filter((i) => !slides[i].hidden);
		return vis.length ? vis : slides.map((_, i) => i);
	});

	function pageNode(i: number): HTMLElement | undefined {
		return stageEl?.querySelectorAll<HTMLElement>(".ppt-page")[i];
	}

	function goTo(i: number) {
		current = Math.min(Math.max(i, 0), Math.max(slides.length - 1, 0));
		scrollGuardUntil = Date.now() + 400;
		pageNode(current)?.scrollIntoView({ block: "start", behavior: "auto" });
	}

	// Keep the focused page visible in the rail as the stage scrolls.
	$effect(() => {
		void current;
		void showRail;
		const el = railEl?.querySelector<HTMLElement>(
			`[data-slide-idx="${current}"]`,
		);
		el?.scrollIntoView({ block: "nearest", behavior: "auto" });
	});

	function onStageScroll() {
		if (scrollRaf) return;
		scrollRaf = requestAnimationFrame(() => {
			scrollRaf = 0;
			if (Date.now() < scrollGuardUntil || !stageEl) return;
			const probe = stageEl.getBoundingClientRect().top + stageH * 0.35;
			const pages = stageEl.querySelectorAll<HTMLElement>(".ppt-page");
			let idx = current;
			pages.forEach((el, i) => {
				if (el.getBoundingClientRect().top <= probe) idx = i;
			});
			if (idx !== current) current = idx;
		});
	}
	const next = () => goTo(current + 1);
	const prev = () => goTo(current - 1);

	const matches = $derived.by(() => {
		const needle = query.trim().toLowerCase();
		if (!needle) return [] as number[];
		return slides
			.map((s, i) => i)
			.filter((i) => slideSearchText(slides[i]).toLowerCase().includes(needle));
	});
	function nextMatch() {
		if (!matches.length) return;
		goTo(matches.find((i) => i > current) ?? matches[0]);
	}

	function startShow() {
		const pos = visibleSlides.indexOf(current);
		showIndex = pos >= 0 ? pos : 0;
		presenterView = false;
		elapsedSec = 0;
		presenting = true;
	}

	function fmtElapsed(sec: number): string {
		const m = Math.floor(sec / 60);
		const s = sec % 60;
		return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
	}
	function showGo(delta: number) {
		showIndex = Math.min(
			Math.max(showIndex + delta, 0),
			Math.max(visibleSlides.length - 1, 0),
		);
	}
	function endShow() {
		const idx = visibleSlides[showIndex];
		if (idx !== undefined) current = idx;
		presenting = false;
		if (typeof document !== "undefined" && document.fullscreenElement) {
			void (document.exitFullscreen() as unknown as Promise<void>)?.catch(() => undefined);
		}
	}

	$effect(() => {
		const onKey = (e: KeyboardEvent) => {
			if (presenting) {
				if (e.key === "Escape") endShow();
				else if (e.key === "ArrowRight" || e.key === " " || e.key === "Enter") {
					e.preventDefault();
					showGo(1);
				} else if (e.key === "ArrowLeft") showGo(-1);
				else if (e.key.toLowerCase() === "n") showNotes = !showNotes;
				else if (e.key.toLowerCase() === "p") presenterView = !presenterView;
				return;
			}
			const t = e.target as HTMLElement | null;
			if (t && /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName)) return;
			if (e.key === "ArrowRight") next();
			else if (e.key === "ArrowLeft") prev();
			else if (e.key === "F5") {
				e.preventDefault();
				startShow();
			}
		};
		window.addEventListener("keydown", onKey);
		return () => window.removeEventListener("keydown", onKey);
	});

	$effect(() => {
		if (!presenting) return;
		const onResize = () => {
			winW = window.innerWidth;
			winH = window.innerHeight;
		};
		onResize();
		window.addEventListener("resize", onResize);
		// Real fullscreen (not just a fixed overlay), like archive1's
		// SlideShow. Failure (no API / no activation) leaves the fixed
		// overlay as a graceful fallback.
		let entered = false;
		const el = showEl;
		try {
			void (el?.requestFullscreen() as unknown as Promise<void>)?.catch(
				() => undefined,
			);
		} catch {
			/* fullscreen unavailable: fixed overlay still works */
		}
		const onFsChange = () => {
			if (document.fullscreenElement) entered = true;
			else if (entered) endShow();
		};
		document.addEventListener("fullscreenchange", onFsChange);
		const timer = window.setInterval(() => {
			elapsedSec += 1;
		}, 1000);
		return () => {
			window.removeEventListener("resize", onResize);
			document.removeEventListener("fullscreenchange", onFsChange);
			window.clearInterval(timer);
			if (document.fullscreenElement) {
				void (document.exitFullscreen() as unknown as Promise<void>)?.catch(
					() => undefined,
				);
			}
		};
	});

	// ---- model helpers ----

	function rgba(hex: string, alpha: number): string {
		const m = /^#([0-9a-f]{6})$/i.exec(hex.trim());
		if (!m) return hex;
		const v = parseInt(m[1], 16);
		return `rgba(${(v >> 16) & 255}, ${(v >> 8) & 255}, ${v & 255}, ${Math.max(0, Math.min(1, alpha))})`;
	}

	function fillCss(fill: Fill | null | undefined): string {
		if (!fill) return "transparent";
		if (fill.kind === "solid") return rgba(fill.color, fill.alpha);
		if (fill.kind === "blip") return `transparent`;
		const stops = fill.stops
			.map((s) => `${rgba(s.color, s.alpha)} ${Math.round(s.pos * 100)}%`)
			.join(", ");
		return fill.gradient_kind === "radial"
			? `radial-gradient(circle, ${stops})`
			: `linear-gradient(${fill.angle + 90}deg, ${stops})`;
	}

	function dashArray(line: LineStyle): string | undefined {
		const sw = Math.max(line.width, 0.75);
		switch (line.dash) {
			case "dash":
				return `${sw * 4} ${sw * 3}`;
			case "lgDash":
				return `${sw * 8} ${sw * 3}`;
			case "dashDot":
				return `${sw * 4} ${sw * 2} ${sw * 0.8} ${sw * 2}`;
			case "sysDash":
			case "dot":
				return `${sw * 0.8} ${sw * 2}`;
			default:
				return undefined;
		}
	}

	function shadowFilter(
		el: Extract<SlideElement, { kind: "text_shape" | "picture" }>,
		k = 1,
	): string {
		if (!el.shadow) return "";
		const sh = el.shadow;
		return `drop-shadow(${(sh.dx * k).toFixed(1)}px ${(sh.dy * k).toFixed(1)}px ${(sh.blur * k).toFixed(1)}px ${rgba(sh.color, sh.alpha)})`;
	}

	function transformOf(el: {
		rot: number;
		flip_h?: boolean;
		flip_v?: boolean;
	}): string {
		const parts: string[] = [];
		if (el.rot) parts.push(`rotate(${el.rot}deg)`);
		const sx = el.flip_h ? -1 : 1;
		const sy = el.flip_v ? -1 : 1;
		if (sx !== 1 || sy !== 1) parts.push(`scale(${sx}, ${sy})`);
		return parts.join(" ");
	}

	function starPoints(cx: number, cy: number, ro: number, ri: number, n: number): string {
		const pts: string[] = [];
		for (let i = 0; i < n * 2; i++) {
			const r = i % 2 === 0 ? ro : ri;
			const a = (Math.PI * i) / n - Math.PI / 2;
			pts.push(`${(cx + r * Math.cos(a)).toFixed(1)},${(cy + r * Math.sin(a)).toFixed(1)}`);
		}
		return pts.join(" ");
	}

	/** SVG path (in element-local pt coordinates) for preset geometries. */
	function geomPath(el: Extract<SlideElement, { kind: "text_shape" }>): string {
		if (el.cust_path) return el.cust_path;
		const { w, h, geom } = el;
		const adj = (i: number, dflt: number) => el.adj[i] ?? (el.adj.length ? 0 : dflt);
		const r2 = (n: number) => n.toFixed(2);
		const poly = (pts: [number, number][]) =>
			"M" + pts.map(([x, y]) => `${r2(x)} ${r2(y)}`).join(" L") + " Z";
		const cutoff = Math.min(w, h) * (adj(0, 0.2929) || 0.2929);
		switch (geom) {
			case "ellipse":
				return `M ${r2(w / 2)} 0 A ${r2(w / 2)} ${r2(h / 2)} 0 1 1 ${r2(w / 2 - 0.01)} 0 Z`;
			case "roundRect": {
				const r = Math.min(w / 2, h / 2, Math.min(w, h) * (adj(0, 0.16667) || 0.16667));
				return `M ${r} 0 H ${r2(w - r)} A ${r} ${r} 0 0 1 ${r2(w)} ${r} V ${r2(h - r)} A ${r} ${r} 0 0 1 ${r2(w - r)} ${r2(h)} H ${r} A ${r} ${r} 0 0 1 0 ${r2(h - r)} V ${r} A ${r} ${r} 0 0 1 ${r} 0 Z`;
			}
			case "triangle":
				return poly([[w / 2, 0], [w, h], [0, h]]);
			case "rtTriangle":
				return poly([[0, 0], [w, h], [0, h]]);
			case "diamond":
				return poly([[w / 2, 0], [w, h / 2], [w / 2, h], [0, h / 2]]);
			case "pentagon":
			case "homePlate":
				return poly([[0, 0], [w * 0.72, 0], [w, h / 2], [w * 0.72, h], [0, h]]);
			case "regularPentagon": {
				const pts: [number, number][] = [];
				for (let i = 0; i < 5; i++) {
					const a = (Math.PI * 2 * i) / 5 - Math.PI / 2;
					pts.push([w / 2 + (w / 2) * Math.cos(a), h / 2 + (h / 2) * Math.sin(a)]);
				}
				return poly(pts);
			}
			case "hexagon":
				return poly([[w * 0.25, 0], [w * 0.75, 0], [w, h / 2], [w * 0.75, h], [w * 0.25, h], [0, h / 2]]);
			case "octagon":
				return poly([[cutoff, 0], [w - cutoff, 0], [w, cutoff], [w, h - cutoff], [w - cutoff, h], [cutoff, h], [0, h - cutoff], [0, cutoff]]);
			case "chevron":
				return poly([[0, 0], [w * 0.8, 0], [w, h / 2], [w * 0.8, h], [0, h], [w * 0.2, h / 2]]);
			case "rightArrow":
				return poly([[0, h * 0.25], [w * 0.62, h * 0.25], [w * 0.62, 0], [w, h / 2], [w * 0.62, h], [w * 0.62, h * 0.75], [0, h * 0.75]]);
			case "leftArrow":
				return poly([[w, h * 0.25], [w * 0.38, h * 0.25], [w * 0.38, 0], [0, h / 2], [w * 0.38, h], [w * 0.38, h * 0.75], [w, h * 0.75]]);
			case "upArrow":
				return poly([[w * 0.25, h], [w * 0.25, h * 0.38], [0, h * 0.38], [w / 2, 0], [w, h * 0.38], [w * 0.75, h * 0.38], [w * 0.75, h]]);
			case "downArrow":
				return poly([[w * 0.25, 0], [w * 0.75, 0], [w * 0.75, h * 0.62], [w, h * 0.62], [w / 2, h], [0, h * 0.62], [w * 0.25, h * 0.62]]);
			case "star5": {
				const pts = starPoints(w / 2, h / 2, Math.min(w, h) / 2, Math.min(w, h) * (adj(0, 0.382) || 0.382) / 2 + Math.min(w, h) * 0.19, 5);
				return "M" + pts.split(" ").join(" L") + " Z";
			}
			case "donut": {
				const ri = Math.min(w, h) * (adj(0, 0.25) || 0.25) * 2;
				const cx = w / 2, cy = h / 2, ro = Math.min(w, h) / 2;
				return `M ${r2(cx - ro)} ${r2(cy)} A ${r2(ro)} ${r2(ro)} 0 1 0 ${r2(cx + ro)} ${r2(cy)} A ${r2(ro)} ${r2(ro)} 0 1 0 ${r2(cx - ro)} ${r2(cy)} Z M ${r2(cx - ri)} ${r2(cy)} A ${r2(ri)} ${r2(ri)} 0 1 1 ${r2(cx + ri)} ${r2(cy)} A ${r2(ri)} ${r2(ri)} 0 1 1 ${r2(cx - ri)} ${r2(cy)} Z`;
			}
			case "line":
			case "straightConnector1":
				return `M 0 0 L ${r2(w)} ${r2(h)}`;
			case "bentConnector3":
				return `M 0 0 L ${r2(w / 2)} 0 L ${r2(w / 2)} ${r2(h)} L ${r2(w)} ${r2(h)}`;
			default:
				return `M 0 0 H ${r2(w)} V ${r2(h)} H 0 Z`;
		}
	}

	function runStyle(r: TextRun, scale = 1): string {
		const parts: string[] = [`font-size:${(r.size * scale).toFixed(1)}px`];
		if (r.bold) parts.push("font-weight:700");
		if (r.italic) parts.push("font-style:italic");
		const deco: string[] = [];
		if (r.underline) deco.push("underline");
		if (r.strike) deco.push("line-through");
		if (deco.length) parts.push(`text-decoration:${deco.join(" ")}`);
		if (r.color) parts.push(`color:${rgba(r.color, r.alpha)}`);
		if (r.font) parts.push(`font-family:"${r.font.replace(/"/g, "")}", sans-serif`);
		if (r.baseline > 0) parts.push("vertical-align:super");
		else if (r.baseline < 0) parts.push("vertical-align:sub");
		return parts.join(";");
	}

	function highlightParts(text: string): { t: string; hit: boolean }[] {
		const needle = query.trim().toLowerCase();
		if (!needle) return [{ t: text, hit: false }];
		const hay = text.toLowerCase();
		const out: { t: string; hit: boolean }[] = [];
		let i = 0;
		let pos = hay.indexOf(needle, i);
		while (pos >= 0) {
			if (pos > i) out.push({ t: text.slice(i, pos), hit: false });
			out.push({ t: text.slice(pos, pos + needle.length), hit: true });
			i = pos + needle.length;
			pos = hay.indexOf(needle, i);
		}
		if (i < text.length) out.push({ t: text.slice(i), hit: false });
		return out.length ? out : [{ t: text, hit: false }];
	}

	function elementText(el: SlideElement): string {
		if (el.kind === "text_shape") {
			return el.text.paras
				.map((p) => p.runs.map((r) => r.text).join(""))
				.join(" ");
		}
		if (el.kind === "table") {
			return el.rows
				.flatMap((row) => row.cells)
				.map((c) => c.text.paras.map((p) => p.runs.map((r) => r.text).join("")).join(" "))
				.join(" ");
		}
		if (el.kind === "chart") {
			return [el.chart.title, ...el.chart.series.map((s) => s.name)].join(" ");
		}
		return "";
	}

	function slideSearchText(s: PresentationSlide): string {
		return [s.title, ...s.elements.map(elementText), s.notes].join(" ");
	}

	const ACCENTS = ["#4472c4", "#ed7d31", "#a5a5a5", "#ffc000", "#5b9bd5", "#70ad47"];
</script>

{#snippet textRuns(runs: TextRun[], scale = 1)}
	{#each runs as r}
		{#if r.text === "\n"}
			<br />
		{:else}
			<span style={runStyle(r, scale)}>
				{#each highlightParts(r.text) as part}
					{#if part.hit}<mark>{part.t}</mark>{:else}{part.t}{/if}
				{/each}
			</span>
		{/if}
	{/each}
{/snippet}

{#snippet textBody(body: TextBody, k = 1)}
	{@const fontScale = k * (body.font_scale ?? 1)}
	{@const lnRed = body.line_reduction ?? 0}
	{#each body.paras as p}
		{@const lh = p.line_spacing
			? p.line_spacing <= 3
				? Math.max(p.line_spacing * (1 - lnRed), 1.08)
				: `${(p.line_spacing * (1 - lnRed) * k).toFixed(1)}px`
			: Math.max(1.2 * (1 - lnRed), 1.05)}
		<p
			dir={p.rtl ? "rtl" : undefined}
			style={`text-align:${p.align};line-height:${lh};margin-left:${p.level * 18 * k}px;margin-top:${p.space_before * k}px;margin-bottom:${p.space_after * k}px;`}
		>
			{#if p.bullet}<span class="ppt-bullet" aria-hidden="true">{p.bullet}</span>{/if}{@render textRuns(p.runs, fontScale)}
		</p>
	{/each}
{/snippet}

{#snippet chartSvg(chart: ChartModel, w: number, h: number)}
	{@const ml = 40}
	{@const mr = 10}
	{@const mt = chart.title ? 26 : 10}
	{@const mb = 24}
	{@const pw = Math.max(w - ml - mr, 10)}
	{@const ph = Math.max(h - mt - mb, 10)}
	<svg viewBox="0 0 {w} {h}" width="100%" height="100%" role="img" aria-label={chart.title || "Chart"}>
		{#if chart.title}
			<text x={w / 2} y={18} text-anchor="middle" font-size="13" font-weight="700" fill="#222">{chart.title}</text>
		{/if}
		{#if chart.kind === "pie" || chart.kind === "doughnut"}
			{@const cx = ml + pw / 2}
			{@const cy = mt + ph / 2}
			{@const rad = Math.min(pw, ph) / 2 - 4}
			{@const inner = chart.kind === "doughnut" ? rad * Math.min(Math.max(chart.hole_size, 0.1), 0.9) : 0}
			{@const total = Math.max(chart.series[0]?.values.reduce((a, b) => a + b, 0) || 0, 1e-9)}
			{@const slices = (chart.series[0]?.values ?? []).map((v, i, arr) => {
				const start = arr.slice(0, i).reduce((a, b) => a + b, 0) / total;
				return { v, start, frac: v / total, color: i === 0 ? (chart.series[0]?.color ?? ACCENTS[0]) : ACCENTS[(i - 1) % ACCENTS.length] };
			})}
			{#each slices as s, i}
				{@const a0 = (s.start * 360 - 90) * (Math.PI / 180)}
				{@const a1 = ((s.start + s.frac) * 360 - 90) * (Math.PI / 180)}
				{@const x0 = cx + rad * Math.cos(a0)}
				{@const y0 = cy + rad * Math.sin(a0)}
				{@const x1 = cx + rad * Math.cos(a1)}
				{@const y1 = cy + rad * Math.sin(a1)}
				{@const large = s.frac > 0.5 ? 1 : 0}
				{#if inner > 0}
					<path
						d={`M ${x0.toFixed(1)} ${y0.toFixed(1)} A ${rad} ${rad} 0 ${large} 1 ${x1.toFixed(1)} ${y1.toFixed(1)} L ${(cx + inner * Math.cos(a1)).toFixed(1)} ${(cy + inner * Math.sin(a1)).toFixed(1)} A ${inner} ${inner} 0 ${large} 0 ${(cx + inner * Math.cos(a0)).toFixed(1)} ${(cy + inner * Math.sin(a0)).toFixed(1)} Z`}
						fill={s.color}
						stroke="#fff"
						stroke-width="1"
					/>
				{:else}
					<path d={`M ${cx} ${cy} L ${x0.toFixed(1)} ${y0.toFixed(1)} A ${rad} ${rad} 0 ${large} 1 ${x1.toFixed(1)} ${y1.toFixed(1)} Z`} fill={s.color} stroke="#fff" stroke-width="1" />
				{/if}
				<title>{chart.categories[i] ?? `Slice ${i + 1}`}: {s.v}</title>
			{/each}
		{:else if chart.kind === "hbar" || chart.kind === "hbar-stacked"}
			{@const maxV = Math.max(...chart.series.flatMap((s) => s.values), 1) * (chart.kind.includes("stacked") ? 1.6 : 1)}
			{#each chart.categories.slice(0, 12) as cat, ci}
				{@const rowH = ph / Math.max(Math.min(chart.categories.length, 12), 1)}
				<text x={ml - 4} y={mt + rowH * ci + rowH / 2 + 3} text-anchor="end" font-size="9" fill="#444">{cat}</text>
				{#each chart.series as s, si}
					{@const v = s.values[ci] ?? 0}
					{@const bw = (v / maxV) * pw * (chart.kind.includes("stacked") ? 0.625 : 0.8)}
					{@const bx = ml + (chart.kind.includes("stacked") ? chart.series.slice(0, si).reduce((a, ps) => a + ((ps.values[ci] ?? 0) / maxV) * pw * 0.625, 0) : 0)}
					<rect x={bx} y={mt + rowH * ci + rowH * 0.15 + si * (rowH * 0.7 / Math.max(chart.series.length, 1))} width={bw} height={rowH * 0.7 / Math.max(chart.series.length, 1)} fill={s.color} />
				{/each}
			{/each}
			<line x1={ml} y1={mt} x2={ml} y2={mt + ph} stroke="#999" />
		{:else if chart.kind === "bar" || chart.kind === "bar-stacked"}
			{@const stacked = chart.kind.includes("stacked")}
			{@const catCount = Math.max(...chart.series.map((s) => s.values.length), 1)}
			{@const maxV = Math.max(1, ...Array.from({ length: catCount }, (_, ci) => stacked ? chart.series.reduce((a, s) => a + (s.values[ci] ?? 0), 0) : Math.max(...chart.series.map((s) => s.values[ci] ?? 0), 0)))}
			{#each chart.series as s, si}
				{#each s.values as v, ci}
					{@const slotW = pw / catCount}
					{@const bw = stacked ? slotW * 0.62 : (slotW * 0.72) / Math.max(chart.series.length, 1)}
					{@const bh = (v / maxV) * ph}
					{@const bx = ml + ci * slotW + (stacked ? slotW * 0.19 : slotW * 0.14 + si * bw)}
					{@const by = stacked ? mt + ph - chart.series.slice(0, si + 1).reduce((a, ps) => a + ((ps.values[ci] ?? 0) / maxV) * ph, 0) : mt + ph - bh}
					<rect x={bx} y={by} width={bw} height={bh} fill={s.color} />
				{/each}
			{/each}
			<line x1={ml} y1={mt + ph} x2={ml + pw} y2={mt + ph} stroke="#999" />
			{#each chart.categories.slice(0, 12) as cat, ci}
				<text x={ml + (ci + 0.5) * (pw / Math.max(chart.categories.length, 1))} y={mt + ph + 14} text-anchor="middle" font-size="9" fill="#444">{cat}</text>
			{/each}
		{:else if chart.kind === "line" || chart.kind === "area"}
			{@const maxV = Math.max(...chart.series.flatMap((s) => s.values), 1)}
			{@const minV = Math.min(0, ...chart.series.flatMap((s) => s.values))}
			{@const range = Math.max(maxV - minV, 1e-9)}
			{#each chart.series as s, si}
				{@const pts = s.values.map((v, i) => `${(ml + (s.values.length <= 1 ? pw / 2 : (i / (s.values.length - 1)) * pw)).toFixed(1)},${(mt + ph - ((v - minV) / range) * ph).toFixed(1)}`).join(" ")}
				{#if chart.kind === "area" && si === 0}
					<polygon points={`${ml},${mt + ph} ${pts} ${ml + pw},${mt + ph}`} fill={s.color} opacity="0.3" />
				{/if}
				<polyline points={pts} fill="none" stroke={s.color} stroke-width="2" />
				{#each s.values as v, i}
					<circle cx={ml + (s.values.length <= 1 ? pw / 2 : (i / (s.values.length - 1)) * pw)} cy={mt + ph - ((v - minV) / range) * ph} r="2.5" fill={s.color} />
				{/each}
			{/each}
			<line x1={ml} y1={mt + ph} x2={ml + pw} y2={mt + ph} stroke="#999" />
		{:else}
			<text x={w / 2} y={h / 2} text-anchor="middle" font-size="12" fill="#444">
				{chart.title ? `${chart.title}: ` : ""}{chart.series.map((s) => `${s.name} (${s.values.join(", ")})`).join("; ") || "Chart data unavailable"}
			</text>
		{/if}
	</svg>
{/snippet}

{#snippet fillDefs(el: Extract<SlideElement, { kind: "text_shape" }>, gid: string)}
	{#if el.fill?.kind === "gradient"}
		{#if el.fill.gradient_kind === "radial"}
			<radialGradient id={gid}>
				{#each el.fill.stops as s}<stop offset={`${Math.round(s.pos * 100)}%`} stop-color={s.color} stop-opacity={s.alpha} />{/each}
			</radialGradient>
		{:else}
			<linearGradient id={gid} x1="0" y1="0" x2="1" y2="1" gradientTransform={`rotate(${el.fill.angle} 0.5 0.5)`}>
				{#each el.fill.stops as s}<stop offset={`${Math.round(s.pos * 100)}%`} stop-color={s.color} stop-opacity={s.alpha} />{/each}
			</linearGradient>
		{/if}
	{:else if el.fill?.kind === "blip"}
		<pattern id={gid} patternUnits="userSpaceOnUse" width={el.w} height={el.h}>
			<image href={el.fill.image} x="0" y="0" width={el.w} height={el.h} preserveAspectRatio="none" />
		</pattern>
	{/if}
{/snippet}

{#snippet elementEl(el: SlideElement, idx: number, k = 1, uid = "m")}
	{#if el.kind === "text_shape"}
		{@const gid = `pptg-${uid}-${idx}`}
		<div
			class="ppt-el"
			style={`left:${el.x * k}px;top:${el.y * k}px;width:${el.w * k}px;height:${el.h * k}px;transform:${transformOf(el)};${shadowFilter(el, k) ? `filter:${shadowFilter(el, k)};` : ""}`}
		>
			<svg class="ppt-shape" viewBox="0 0 {el.w} {el.h}" preserveAspectRatio="none" aria-hidden="true">
				<defs>{@render fillDefs(el, gid)}</defs>
				<path
					d={geomPath(el)}
					fill={el.fill?.kind === "solid" ? el.fill.color : el.fill ? `url(#${gid})` : "none"}
					fill-opacity={el.fill?.kind === "solid" ? el.fill.alpha : 1}
					fill-rule={el.cust_path ? "evenodd" : undefined}
					stroke={el.line?.color ?? "none"}
					stroke-opacity={el.line?.alpha ?? 1}
					stroke-width={el.line?.width ?? 0}
					stroke-dasharray={el.line ? dashArray(el.line) : undefined}
				/>
			</svg>
			{#if el.text.paras.length}
				<div
					class="ppt-text"
					style={`padding:${el.text.insets[1] * k}px ${el.text.insets[2] * k}px ${el.text.insets[3] * k}px ${el.text.insets[0] * k}px;justify-content:${el.text.anchor === "middle" ? "center" : el.text.anchor === "bottom" ? "flex-end" : "flex-start"}`}
				>
					{@render textBody(el.text, k)}
				</div>
			{/if}
		</div>
	{:else if el.kind === "picture"}
		{@const l = Math.min(Math.max(el.crop[0] ?? 0, 0), 0.95)}
		{@const t = Math.min(Math.max(el.crop[1] ?? 0, 0), 0.95)}
		{@const r = Math.min(Math.max(el.crop[2] ?? 0, 0), 0.95)}
		{@const b = Math.min(Math.max(el.crop[3] ?? 0, 0), 0.95)}
		{@const iw = 100 / Math.max(1 - l - r, 0.05)}
		{@const ih = 100 / Math.max(1 - t - b, 0.05)}
		<div
			class="ppt-el ppt-pic"
			style={`left:${el.x * k}px;top:${el.y * k}px;width:${el.w * k}px;height:${el.h * k}px;transform:${transformOf(el)};border-radius:${el.geom === "ellipse" ? "50%" : el.geom === "roundRect" ? `${12 * k}px` : "0"};${el.line ? `border:${el.line.width * k}px solid ${rgba(el.line.color, el.line.alpha)};` : ""}${shadowFilter(el, k) ? `filter:${shadowFilter(el, k)};` : ""}`}
		>
			<img
				src={el.image}
				alt=""
				draggable="false"
				style={`position:absolute;width:${iw}%;height:${ih}%;left:${(-l * iw).toFixed(2)}%;top:${(-t * ih).toFixed(2)}%;object-fit:fill;${el.flip_h ? "transform:scaleX(-1);" : ""}${el.flip_v ? "transform:scaleY(-1);" : ""}`}
			/>
		</div>
	{:else if el.kind === "table"}
		<div
			class="ppt-el"
			style={`left:${el.x * k}px;top:${el.y * k}px;width:${el.w * k}px;height:${el.h * k}px;transform:${el.rot ? `rotate(${el.rot}deg)` : ""}`}
		>
			<table class="ppt-table" style={`font-size:${12 * k}px`}>
				{#if el.cols.length}
					<colgroup>
						{#each el.cols as c}<col style={`width:${(c / Math.max(el.cols.reduce((a, b) => a + b, 0), 1)) * 100}%`} />{/each}
					</colgroup>
				{/if}
				<tbody>
				{#each el.rows as row}
					<tr style={row.height ? `height:${row.height * k}px` : undefined}>
						{#each row.cells as cell}
							<td colspan={cell.col_span} rowspan={cell.row_span} style={`background:${fillCss(cell.fill)}`}>
								{@render textBody(cell.text, k)}
							</td>
						{/each}
					</tr>
				{/each}
				</tbody>
			</table>
		</div>
	{:else if el.kind === "chart"}
		<div
			class="ppt-el"
			style={`left:${el.x * k}px;top:${el.y * k}px;width:${el.w * k}px;height:${el.h * k}px;transform:${el.rot ? `rotate(${el.rot}deg)` : ""}`}
		>
			{@render chartSvg(el.chart, el.w, el.h)}
		</div>
	{:else}
		<div
			class="ppt-el ppt-placeholder"
			style={`left:${el.x * k}px;top:${el.y * k}px;width:${el.w * k}px;height:${el.h * k}px;transform:${el.rot ? `rotate(${el.rot}deg)` : ""}`}
		>
			{el.label}
		</div>
	{/if}
{/snippet}

{#snippet slideCanvas(s: PresentationSlide, scale: number, uid = "stage")}
	<div
		class="ppt-slide"
		style={`width:${model.width * scale}px;height:${model.height * scale}px;background:${s.background ? fillCss(s.background) : "#ffffff"};${s.background?.kind === "blip" ? `background-image:url("${s.background.image}");background-size:cover;` : ""}`}
	>
		{#each s.elements as el, i}
			{@render elementEl(el, i, scale, `${uid}-${s.number}`)}
		{/each}
	</div>
{/snippet}

<div class="ppt-viewer">

	<header class="ppt-toolbar">
		{#if !inSplit}
			<div class="ppt-toolbar-title">
				<h1 title={title}>{title}</h1>
				<span class="doc-kind-chip">PowerPoint</span>
				<span class="ppt-meta">
					{slides.length} {slides.length === 1 ? "slide" : "slides"}
				</span>
			</div>
		{/if}
		<div class="ppt-toolbar-actions">
			<TooltipButton
				class="doc-tool-button {showRail ? "is-active" : ""}"
				onclick={() => (showRail = !showRail)}
				aria-pressed={showRail}
				aria-label="Toggle pages panel"
				label="Pages"
			>
				<Icon name="panel-left" size={15} />
			</TooltipButton>
			<span class="ppt-sep" aria-hidden="true"></span>
			<TooltipButton class="doc-tool-button" onclick={prev} disabled={current === 0} aria-label="Previous slide" label="Previous slide" shortcut="←">
				<Icon name="chevron-left" size={15} />
			</TooltipButton>
			<span class="ppt-counter">{slides.length ? current + 1 : 0} / {slides.length}</span>
			<TooltipButton class="doc-tool-button" onclick={next} disabled={current >= slides.length - 1} aria-label="Next slide" label="Next slide" shortcut="→">
				<Icon name="chevron-right" size={15} />
			</TooltipButton>
			<span class="ppt-sep" aria-hidden="true"></span>
			<MagnificationPill
				percent={Math.round(effZoom * 100)}
				current={zoomCurrent}
				onZoomOut={() => stepZoom(1 / 1.25)}
				onZoomIn={() => stepZoom(1.25)}
				onSelect={applyZoom}
			/>
			<span class="ppt-sep" aria-hidden="true"></span>
			<div class="ppt-find">
				<Icon name="search" size={15} />
				<input
					bind:value={query}
					placeholder="Find in slides"
					aria-label="Find in slides"
					onkeydown={(e) => {
						if (e.key === "Enter") nextMatch();
					}}
				/>
				{#if query}
					<button type="button" class="ppt-find-clear" onclick={() => (query = "")} aria-label="Clear search">
						<Icon name="close" size={11} />
					</button>
				{/if}
			</div>
			{#if query}
				<span class="ppt-meta">{matches.length} {matches.length === 1 ? "slide" : "slides"}</span>
			{/if}
			<span class="ppt-sep" aria-hidden="true"></span>
			<Tooltip label="Speaker notes">
				<button type="button" class="doc-tool-button {showNotes ? "is-active" : ""}" aria-pressed={showNotes} onclick={() => (showNotes = !showNotes)}>Notes</button>
			</Tooltip>
			<TooltipButton class="doc-tool-button" onclick={startShow} aria-label="Start slide show" label="Slide show" shortcut="F5">
				<Icon name="presentation" size={15} />
			</TooltipButton>
			{#if !inSplit && onToggleFocusMode}
				<FocusModeButton class="doc-tool-button" active={focusMode} onToggle={onToggleFocusMode} />
			{/if}
			{#if !inSplit && onClose}
				<TooltipButton class="doc-tool-button" onclick={onClose} aria-label="Close document" label="Close document">
					<Icon name="close" size={15} />
				</TooltipButton>
			{/if}
		</div>
	</header>

	{#if model.notice}
		<div class="ppt-notice" role="status">{model.notice}</div>
	{/if}

	{#if !slides.length}
		<div class="ppt-empty">This presentation has no slides.</div>
	{:else}
		<div class="ppt-body">
			{#if showRail}
				<aside class="ppt-rail" aria-label="Pages" bind:this={railEl}>
					{#each slides as sld, i}
						<button
							type="button"
							data-slide-idx={i}
							class="ppt-rail-item {i === current ? "is-active" : ""} {matches.includes(i) ? "has-match" : ""}"
							onclick={() => goTo(i)}
							aria-current={i === current ? "true" : undefined}
							aria-label={`Slide ${sld.number}${sld.hidden ? " (hidden)" : ""}: ${sld.title || "untitled"}`}
						>
							<span
								class="ppt-thumb"
								style={`width:${thumbW}px;height:${Math.round((thumbW * model.height) / model.width)}px;`}
							>
								{@render slideCanvas(sld, thumbW / model.width, "thumb")}
							</span>
							<span class="ppt-rail-head">
								<span class="ppt-rail-num">{sld.number}</span>
								<span class="ppt-rail-title">
									{#each highlightParts(sld.title || `Slide ${sld.number}`) as part}
										{#if part.hit}<mark>{part.t}</mark>{:else}{part.t}{/if}
									{/each}
								</span>
								{#if sld.hidden}<span class="ppt-hidden-badge">Hidden</span>{/if}
							</span>
						</button>
					{/each}
				</aside>
			{/if}

			<div
				class="ppt-stage"
				bind:this={stageEl}
				bind:clientWidth={stageW}
				bind:clientHeight={stageH}
				onscroll={onStageScroll}
			>
				{#each slides as sld, i}
					<div
						class="ppt-page"
						style={`width:${model.width * effZoom}px;content-visibility:auto;contain-intrinsic-size:${model.width * effZoom}px ${model.height * effZoom}px;`}
					>
						{@render slideCanvas(sld, effZoom)}
						{#if showNotes && sld.notes}
							<div class="ppt-slide-notes">{sld.notes}</div>
						{/if}
					</div>
				{/each}
			</div>
		</div>
	{/if}
</div>

{#if presenting && slides.length}
	{@const showSlide = slides[visibleSlides[showIndex] ?? 0]}
	{@const nextSlideIdx = visibleSlides[showIndex + 1]}
	{@const nextSlide = nextSlideIdx !== undefined ? slides[nextSlideIdx] : null}
	<div
		bind:this={showEl}
		class="ppt-show"
		role="dialog"
		aria-label="Slide show"
		tabindex="0"
		onclick={() => showGo(1)}
		onkeydown={(e) => {
			if (e.key === "Escape") endShow();
			else if (e.key === "ArrowRight" || e.key === " ") showGo(1);
			else if (e.key === "ArrowLeft") showGo(-1);
		}}
	>
		<button type="button" class="ppt-show-close doc-tool-button" onclick={(e) => { e.stopPropagation(); endShow(); }} aria-label="End slide show">
			<Icon name="close" size={18} />
		</button>
		{#if presenterView && showSlide}
			<div class="ppt-presenter">
				<div class="ppt-presenter-main">
					<div style={`width:${model.width * presenterScale}px;height:${model.height * presenterScale}px;flex:none;`}>
						{@render slideCanvas(showSlide, presenterScale, "pmain")}
					</div>
					<span>{showIndex + 1} / {visibleSlides.length}</span>
				</div>
				<aside class="ppt-presenter-side">
					<div>
						<h4>Next slide</h4>
						{#if nextSlide}
							<div style={`width:${model.width * nextScale}px;height:${model.height * nextScale}px;`}>
								{@render slideCanvas(nextSlide, nextScale, "pnext")}
							</div>
						{:else}
							<p class="ppt-presenter-empty">No next slide</p>
						{/if}
					</div>
					<div class="ppt-presenter-clock" aria-label="Elapsed time">{fmtElapsed(elapsedSec)}</div>
					<section class="ppt-presenter-notes">
						<h4>Speaker notes</h4>
						<p>{showSlide.notes || "No speaker notes."}</p>
					</section>
					<button
						type="button"
						class="ppt-show-btn"
						onclick={(e) => {
							e.stopPropagation();
							presenterView = false;
						}}
					>
						Leave presenter view
					</button>
				</aside>
			</div>
		{:else}
			{#if showSlide}
				<div style={`width:${model.width * showScale}px;height:${model.height * showScale}px;flex:none;`}>
					{@render slideCanvas(showSlide, showScale, "show")}
				</div>
			{/if}
			<div class="ppt-show-bar">
				<span>{showIndex + 1} / {visibleSlides.length}</span>
				<button
					type="button"
					class="ppt-show-btn"
					onclick={(e) => {
						e.stopPropagation();
						presenterView = true;
					}}
				>
					Presenter view
				</button>
				{#if showNotes && showSlide?.notes}
					<span class="ppt-show-notes">{showSlide.notes}</span>
				{/if}
			</div>
		{/if}
	</div>
{/if}

<style>
	.ppt-viewer {
		display: flex;
		flex-direction: column;
		height: 100%;
		min-height: 0;
		flex: 1;
	}
	.ppt-toolbar {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 12px;
		padding: 8px 12px;
		border-bottom: 1px solid var(--line, #ccc);
		flex-wrap: wrap;
	}
	.ppt-toolbar-title {
		display: flex;
		align-items: baseline;
		gap: 10px;
		min-width: 0;
	}
	.ppt-toolbar-title h1 {
		font-size: 15px;
		margin: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		max-width: 420px;
	}
	.ppt-toolbar-actions {
		display: flex;
		align-items: center;
		gap: 6px;
		flex-wrap: wrap;
	}
	.ppt-meta {
		font-size: 12px;
		color: var(--ink-soft, #666);
		white-space: nowrap;
	}
	.ppt-counter {
		font-size: 12px;
		min-width: 52px;
		text-align: center;
	}
	.ppt-notice {
		padding: 6px 12px;
		font-size: 12px;
		border-bottom: 1px solid var(--line, #ccc);
	}
	.ppt-find {
		display: flex;
		align-items: center;
		gap: 6px;
		height: 32px;
		padding: 0 8px;
		border: 1px solid var(--line-strong, #555);
		border-radius: 7px;
		background: var(--surface);
		color: var(--ink-faint);
	}
	.ppt-find:focus-within {
		border-color: var(--accent);
		box-shadow: 0 0 0 2px color-mix(in srgb, var(--accent) 16%, transparent);
	}
	.ppt-find input {
		width: 150px;
		height: 100%;
		padding: 0;
		border: 0;
		background: transparent;
		color: var(--ink);
		font-size: 12px;
		outline: none;
	}
	.ppt-find input::placeholder {
		color: var(--ink-faint);
	}
	.ppt-find-clear {
		display: flex;
		align-items: center;
		justify-content: center;
		width: 19px;
		height: 19px;
		padding: 0;
		border: 0;
		border-radius: 50%;
		background: color-mix(in srgb, var(--ink) 8%, transparent);
		color: var(--ink-soft);
		line-height: 1;
		cursor: pointer;
	}
	.ppt-find-clear:hover {
		background: color-mix(in srgb, var(--ink) 14%, transparent);
	}
	.ppt-body {
		flex: 1;
		display: flex;
		min-height: 0;
	}
	.ppt-rail {
		width: 190px;
		flex: none;
		overflow-y: auto;
		border-inline-end: 1px solid var(--line, #ccc);
		padding: 8px;
		display: flex;
		flex-direction: column;
		gap: 4px;
	}
	.ppt-rail-item {
		content-visibility: auto;
		contain-intrinsic-size: 168px 172px;
		display: flex;
		flex-direction: column;
		align-items: stretch;
		gap: 6px;
		text-align: left;
		background: transparent;
		border: 1px solid transparent;
		border-radius: 6px;
		padding: 6px 8px;
		color: inherit;
		cursor: pointer;
		font: inherit;
		font-size: 13px;
	}
	.ppt-rail-item.is-active {
		background: var(--accent-soft, #eee);
		border-color: var(--line, #ccc);
	}
	.ppt-rail-item.has-match {
		border-color: #e0a800;
	}
	.ppt-thumb {
		overflow: hidden;
		border-radius: 4px;
		box-shadow: 0 1px 6px rgb(0 0 0 / 0.35);
		pointer-events: none;
		flex: none;
	}
	.ppt-thumb .ppt-slide {
		box-shadow: none;
	}
	.ppt-rail-head {
		display: flex;
		align-items: center;
		gap: 8px;
		width: 100%;
	}
	.ppt-sep {
		width: 1px;
		height: 20px;
		background: var(--line, #555);
		flex: none;
	}
	.ppt-page {
		flex: none;
		display: flex;
		flex-direction: column;
		gap: 10px;
	}
	.ppt-slide-notes {
		white-space: pre-wrap;
		line-height: 1.5;
		font-size: 13px;
		background: var(--surface, #fff);
		color: var(--ink, #111);
		border: 1px solid var(--line, #ccc);
		border-radius: 8px;
		padding: 10px 14px;
	}
	.ppt-rail-num {
		font-variant-numeric: tabular-nums;
		color: var(--ink-soft, #666);
		min-width: 22px;
	}
	.ppt-rail-title {
		flex: 1;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.ppt-hidden-badge {
		font-size: 10px;
		padding: 1px 6px;
		border-radius: 999px;
		border: 1px solid var(--line, #999);
		color: var(--ink-soft, #666);
	}
	.ppt-stage {
		flex: 1;
		overflow-y: auto;
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: 24px;
		padding: 24px;
		background: color-mix(in srgb, var(--ink, #000) 9%, transparent);
		min-width: 0;
	}
	.ppt-slide {
		position: relative;
		flex: none;
		overflow: hidden;
		box-shadow: 0 4px 24px rgb(0 0 0 / 0.25);
		color: #111;
		font-family: "Segoe UI", Calibri, Arial, sans-serif;
	}
	.ppt-el {
		position: absolute;
	}
	.ppt-shape {
		position: absolute;
		inset: 0;
		width: 100%;
		height: 100%;
	}
	.ppt-text {
		position: absolute;
		inset: 0;
		display: flex;
		flex-direction: column;
		overflow: visible;
	}
	.ppt-text p {
		margin: 0;
	}
	.ppt-bullet {
		margin-inline-end: 0.5em;
	}
	.ppt-pic {
		overflow: hidden;
	}
	.ppt-pic img {
		max-width: none;
	}
	.ppt-table {
		width: 100%;
		height: 100%;
		border-collapse: collapse;
		table-layout: fixed;
		font-size: 12px;
	}
	.ppt-table td {
		border: 1px solid rgb(0 0 0 / 0.25);
		padding: 4px;
		vertical-align: middle;
		overflow: hidden;
	}
	.ppt-table td p {
		margin: 0;
	}
	.ppt-placeholder {
		display: flex;
		align-items: center;
		justify-content: center;
		border: 1.5px dashed #999;
		color: #666;
		font-size: 13px;
		background: rgb(127 127 127 / 0.08);
		text-align: center;
		padding: 8px;
	}
	.ppt-empty {
		padding: 40px;
		text-align: center;
		color: var(--ink-soft, #666);
	}
	.ppt-show {
		position: fixed;
		inset: 0;
		background: #000;
		color: #fff;
		z-index: 1000;
		display: flex;
		align-items: center;
		justify-content: center;
		cursor: pointer;
	}
	.ppt-presenter {
		display: flex;
		gap: 24px;
		align-items: flex-start;
		width: 100%;
		padding: 48px 32px 32px;
		box-sizing: border-box;
		height: 100%;
	}
	.ppt-presenter-main {
		flex: 1;
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: 14px;
		min-width: 0;
	}
	.ppt-presenter-side {
		width: 320px;
		flex: none;
		display: flex;
		flex-direction: column;
		gap: 18px;
		max-height: 100%;
		overflow-y: auto;
	}
	.ppt-presenter-side h4 {
		margin: 0 0 8px;
		font-size: 12px;
		letter-spacing: 0.08em;
		text-transform: uppercase;
		opacity: 0.75;
	}
	.ppt-presenter-clock {
		font-size: 28px;
		font-variant-numeric: tabular-nums;
	}
	.ppt-presenter-notes p {
		margin: 0;
		line-height: 1.5;
		white-space: pre-wrap;
	}
	.ppt-presenter-empty {
		opacity: 0.7;
		margin: 0;
	}
	.ppt-show-btn {
		pointer-events: auto;
		background: rgb(255 255 255 / 0.12);
		color: #fff;
		border: 1px solid rgb(255 255 255 / 0.35);
		border-radius: 7px;
		padding: 6px 14px;
		font: inherit;
		font-size: 13px;
		cursor: pointer;
		width: fit-content;
	}
	.ppt-show-btn:hover {
		background: rgb(255 255 255 / 0.22);
	}
	.ppt-show-close {
		position: absolute;
		top: 12px;
		right: 12px;
	}
	.ppt-show-bar {
		position: absolute;
		bottom: 14px;
		left: 0;
		right: 0;
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: 6px;
		font-size: 13px;
		pointer-events: none;
		padding: 0 24px;
		text-align: center;
	}
	.ppt-show-notes {
		max-width: 720px;
		opacity: 0.85;
	}
	mark {
		background: #ffd54d;
		color: inherit;
		padding: 0 1px;
		border-radius: 2px;
	}
	@media print {
		.ppt-toolbar,
		.ppt-rail,
		.ppt-notice,
		.ppt-show {
			display: none !important;
		}
		.ppt-stage {
			overflow: visible;
			padding: 0;
			background: #fff;
			gap: 0;
		}
		.ppt-page {
			content-visibility: visible !important;
			break-after: page;
			page-break-after: always;
		}
		.ppt-slide {
			box-shadow: none;
		}
		.ppt-viewer {
			height: auto;
		}
	}
	@media (max-width: 760px) {
		.ppt-rail {
			display: none;
		}
	}
</style>
