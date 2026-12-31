// Movement that explains: a second device joins the room and both share one line of time; each
// window of the app stands up as you reach it. Without GSAP, or with reduced motion, everything is simply in place.
if (globalThis.gsap && globalThis.ScrollTrigger) {
	gsap.registerPlugin(ScrollTrigger);
	// The address bar of a phone comes and goes: that is not a new layout.
	ScrollTrigger.config({ ignoreMobileResize: true });
	const all = (s) => gsap.utils.toArray(s);
	const root = document.documentElement;
	const mm = gsap.matchMedia();

	mm.add({
		moves: "(prefers-reduced-motion: no-preference) and (min-height: 560px)",
		calm: "(prefers-reduced-motion: reduce), (max-height: 559px)",
		wide: "(min-width: 861px)",
		narrow: "(max-width: 860px)",
	}, (context) => {
		const { moves, wide } = context.conditions;
		root.classList.toggle("moves", moves);

		if (moves) {
			if (wide) gsap.fromTo(".stage .window", { rotateX: 16, scale: 0.94, transformOrigin: "50% 100%" }, { rotateX: 0, scale: 1, ease: "none", scrollTrigger: { trigger: ".stage", start: "top bottom", end: "top 25%", scrub: true } });
			if (wide) gsap.fromTo(".stage .phone", { yPercent: 28 }, { yPercent: 0, ease: "none", scrollTrigger: { trigger: ".stage", start: "top 80%", end: "bottom bottom", scrub: true } });

			const [one, two, three] = all(".steps li"), rest = wide ? 0.3 : 0;
			const swap = (from, to, at) => {
				story.to(from, { opacity: rest, y: wide ? 0 : -14, duration: 0.35 }, at);
				story.fromTo(to, { opacity: rest, y: wide ? 0 : 14 }, { opacity: 1, y: 0, duration: 0.35 }, at + (wide ? 0 : 0.25));
			};
			const story = gsap.timeline({
				defaults: { ease: "power2.out" },
				scrollTrigger: { trigger: ".together", start: "top top", end: "bottom bottom", scrub: 0.4 },
			});
			// Alone in the middle, the first device moves over to make room for the guest.
			if (!wide) story.fromTo(".pair .other", { xPercent: 54 }, { xPercent: 0, duration: 1, ease: "power2.inOut" }, 0.9);
			story.fromTo(".pair .guest", { xPercent: wide ? 130 : 150, rotate: 8, opacity: 0 }, { xPercent: 0, rotate: 0, opacity: 1, duration: 1 }, 0.95);
			swap(one, two, 0.8);
			swap(two, three, 2.3);
			story.fromTo(".sync", { opacity: 0 }, { opacity: 1, duration: 0.3 }, 2.3);
			story.fromTo(".sync i", { scaleX: 0 }, { scaleX: 1, duration: 1.4, ease: "none" }, 2.4);
		}

		return () => root.classList.remove("moves");
	});

	// Measuring the page again stops the browser on its way to a linked section (/#videos). It goes
	// there once more, unless the visitor has already taken over.
	let theirs = false;
	for (const act of ["wheel", "touchstart", "pointerdown", "keydown"]) addEventListener(act, () => { theirs = true; }, { once: true, passive: true });
	const land = () => {
		const place = location.hash.length > 1 && document.getElementById(location.hash.slice(1));
		if (place && !theirs) place.scrollIntoView({ behavior: "instant" });
	};
	ScrollTrigger.addEventListener("refresh", land);
	addEventListener("load", land);
	document.fonts?.ready.then(() => ScrollTrigger.refresh());
}
