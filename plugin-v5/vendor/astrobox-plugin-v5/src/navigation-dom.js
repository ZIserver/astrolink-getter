/** Mount the navigation bar, page outlet and optional tab bar inside a plugin document. */
export function mountNavigation(root, router, {
  pages,
  web,
  showHeader = true,
  showTabBar = true,
  tabIcons,
  tabBarAppearance,
  animatePages = true,
  headerActions,
  backLabel = "Back",
  tabBarLabel = "Pages",
}) {
  const document = root.ownerDocument;
  const reducedMotion = animatePages && document.defaultView?.matchMedia?.("(prefers-reduced-motion: reduce)");
  const controls = new AbortController();
  const listenerOptions = { signal: controls.signal };
  const mounted = new Map();

  function create(tag, part) {
    const element = document.createElement(tag);
    element.className = part ? `ab-v5-nav__${part}` : "ab-v5-nav";
    return element;
  }

  const frame = create("div");
  const outlet = create("div", "outlet");
  const hosted = document.defaultView?.__ASTROBOX_WEB_NAVIGATION__ === true;
  const localHeader = showHeader && !hosted;
  const back = localHeader ? create("button", "back") : null;
  const title = localHeader ? create("h1", "title") : null;
  if (back && title) {
    const header = create("header", "header");
    back.type = "button";
    back.title = backLabel;
    back.setAttribute("aria-label", backLabel);
    back.addEventListener("click", () => router.navigateBack(), listenerOptions);
    header.append(back, title);
    if (headerActions) {
      const actions = create("div", "actions");
      actions.append(headerActions);
      header.append(actions);
    }
    frame.append(header);
  } else if (hosted && showHeader && headerActions) {
    const actions = create("div", "toolbar");
    actions.append(headerActions);
    frame.append(actions);
  }
  frame.append(outlet);

  const tabBar = showTabBar && router.tabs.length > 0 ? create("nav", "tabs") : null;
  if (tabBar) {
    tabBar.setAttribute("aria-label", tabBarLabel);
    if (tabBarAppearance?.iconBackground === false) tabBar.setAttribute("data-icon-background", "none");
    if (tabBarAppearance?.hoverBackground === false) tabBar.setAttribute("data-hover-background", "none");
  }
  const tabButtons = tabBar ? router.tabs.map(({ name, label }) => {
    const button = create("button", "tab");
    button.type = "button";
    button.title = label;
    const icons = tabIcons && Object.hasOwn(tabIcons, name) ? tabIcons[name] : undefined;
    const icon = icons ? create("img", "tab-icon") : null;
    if (icon) {
      icon.alt = "";
      icon.draggable = false;
      icon.setAttribute("aria-hidden", "true");
      button.append(icon);
    }
    const text = create("span", "tab-label");
    text.textContent = label;
    button.append(text);
    button.addEventListener("click", () => router.switchTab(name), listenerOptions);
    tabBar.append(button);
    return { name, button, icon, icons };
  }) : [];
  if (tabBar) frame.append(tabBar);

  let active;
  let shownStack = [];
  let stopTransition;
  let preview;
  let rendering = false;
  let disposed = false;

  reducedMotion?.addEventListener?.("change", () => {
    if (reducedMotion.matches) {
      preview?.clear();
      stopTransition?.();
    }
  }, listenerOptions);

  function removePage(route, view, retainContainer = false) {
    mounted.delete(route);
    if (!retainContainer) view.container.remove();
    view.cleanup?.();
  }

  // Preview the already mounted predecessor. No route change, focus change or
  // lifecycle callbacks until the host actually commits navigate-back.
  function previewBack(progress) {
    if (disposed || !animatePages || reducedMotion?.matches) return;
    if (progress === 0) {
      preview?.cancel();
      return;
    }
    const { stack, current } = router.getSnapshot();
    const target = stack.at(-2);
    if (!target || active !== current) return;
    if (!preview) {
      const front = mounted.get(current)?.container;
      const behind = mounted.get(target)?.container;
      if (!front?.animate || !behind?.animate) return;
      stopTransition?.();
      const rtl = document.defaultView?.getComputedStyle?.(frame).direction === "rtl";
      const direction = rtl ? -1 : 1;
      const animations = [];
      let canceling = false;
      const clear = () => {
        if (preview?.clear !== clear) return;
        preview = undefined;
        for (const animation of animations) animation.cancel();
        front.removeAttribute("data-ab-v5-entering");
        behind.removeAttribute("data-ab-v5-exiting");
      };
      preview = {
        target, clear, progress,
        seek(value) {
          canceling = false;
          this.progress = value;
          for (const animation of animations) {
            animation.pause();
            animation.currentTime = value * 220;
          }
        },
        cancel() {
          if (canceling) return;
          canceling = true;
          for (const animation of animations) {
            animation.playbackRate = -1;
            animation.play();
          }
        },
      };
      front.setAttribute("data-ab-v5-entering", "");
      behind.setAttribute("data-ab-v5-exiting", "");
      const timing = { duration: 220, easing: "linear", fill: "both" };
      try {
        animations.push(front.animate([
          { transform: "translate3d(0,0,0)" },
          { transform: `translate3d(${direction * 100}%,0,0)` },
        ], timing));
        animations.push(behind.animate([
          { transform: `translate3d(${-direction * 22}%,0,0)`, opacity: .65 },
          { transform: "translate3d(0,0,0)", opacity: 1 },
        ], timing));
        animations[0].addEventListener("finish", () => { if (canceling) clear(); });
      } catch {
        clear();
        return;
      }
    }
    preview.seek(Math.min(1, progress));
  }

  function transitionPages(previous, leaving, entering, direction, fromProgress) {
    const outgoing = leaving.container;
    const incoming = entering.container;
    const oldInert = outgoing.inert;
    const oldAriaHidden = outgoing.getAttribute("aria-hidden");
    const animations = [];
    const finish = () => {
      if (stopTransition !== finish) return;
      stopTransition = undefined;
      for (const animation of animations) animation.cancel();
      outgoing.removeAttribute("data-ab-v5-exiting");
      incoming.removeAttribute("data-ab-v5-entering");
      outgoing.removeAttribute("data-ab-v5-returning");
      outgoing.inert = oldInert;
      if (oldAriaHidden === null) outgoing.removeAttribute("aria-hidden");
      else outgoing.setAttribute("aria-hidden", oldAriaHidden);
      if (mounted.get(previous) !== leaving) outgoing.remove();
    };
    stopTransition = finish;
    outgoing.inert = true;
    outgoing.setAttribute("aria-hidden", "true");
    outgoing.setAttribute("data-ab-v5-exiting", "");
    incoming.setAttribute("data-ab-v5-entering", "");
    if (fromProgress !== undefined) outgoing.setAttribute("data-ab-v5-returning", "");

    const timing = { duration: 200, easing: "cubic-bezier(.2,.75,.25,1)", fill: "both" };
    try {
      const swipe = fromProgress !== undefined;
      if (swipe) timing.duration = Math.max(60, (1 - fromProgress) * 220);
      const remaining = 1 - (fromProgress ?? 0);
      animations.push(outgoing.animate(swipe ? [
        { transform: `translate3d(${-direction * fromProgress * 100}%,0,0)` },
        { transform: `translate3d(${-direction * 100}%,0,0)` },
      ] : [
        { transform: "translateX(0px)", opacity: 1 },
        { transform: `translateX(${-direction * 12}px)`, opacity: 0 },
      ], timing));
      const animation = incoming.animate(swipe ? [
        { transform: `translate3d(${direction * remaining * 22}%,0,0)`, opacity: 1 - .35 * remaining },
        { transform: "translate3d(0,0,0)", opacity: 1 },
      ] : [
        { transform: `translateX(${direction * 24}px)`, opacity: 0 },
        { transform: "translateX(0px)", opacity: 1 },
      ], timing);
      animations.push(animation);
      animation.addEventListener("finish", finish, { once: true });
      animation.addEventListener("cancel", finish, { once: true });
    } catch {
      finish();
    }
  }

  function renderViews(snapshot, leaving) {
    const { current, stack, canGoBack } = snapshot;
    const previous = active;
    if (previous && previous !== current) {
      const oldView = mounted.get(previous);
      active = undefined;
      if (oldView) {
        oldView.container.hidden = true;
        oldView.onHide?.();
      }
      if (disposed || router.getSnapshot() !== snapshot) return;
    }
    if (back && title) {
      back.hidden = !canGoBack;
      title.textContent = current.title;
    }
    if (tabBar) tabBar.hidden = !current.isTab;
    for (const { name, button, icon, icons } of tabButtons) {
      const selected = current.name === name;
      if (selected) button.setAttribute("aria-current", "page");
      else button.removeAttribute("aria-current");
      if (icon) {
        const source = selected ? icons.selectedSrc ?? icons.src : icons.src;
        if (icon.getAttribute("src") !== source) icon.setAttribute("src", source);
      }
    }

    for (const [route, view] of mounted) {
      if (stack.includes(route)) {
        view.container.hidden = route !== current;
      } else {
        removePage(route, view, view === leaving);
        if (disposed || router.getSnapshot() !== snapshot) return;
      }
    }

    let view = mounted.get(current);
    if (!view) {
      const page = Object.hasOwn(pages, current.name) && pages[current.name];
      if (typeof page !== "function") throw new TypeError(`Missing page renderer: ${current.name}`);
      const container = create("section", "page");
      container.tabIndex = -1;
      container.setAttribute("aria-label", current.title);
      view = { container, cleanup: undefined };
      mounted.set(current, view);
      outlet.append(container);
      try {
        const lifecycle = page({ container, route: current, router });
        if (typeof lifecycle === "function") view.cleanup = lifecycle;
        else if (lifecycle) {
          view.onShow = lifecycle.onShow;
          view.onHide = lifecycle.onHide;
          view.cleanup = lifecycle.onUnload;
        }
      } catch (error) {
        removePage(current, view);
        throw error;
      }
      if (disposed) {
        view.cleanup?.();
        return;
      }
    }

    if (router.getSnapshot() !== snapshot) return;
    if (active !== current) {
      active = current;
      shownStack = stack;
      if (previous) view.container.focus({ preventScroll: true });
      view.onShow?.();
    }
    return view;
  }

  function render(snapshot) {
    const previous = active;
    const { current, stack } = snapshot;
    const fromProgress = preview?.target === current ? preview.progress : undefined;
    preview?.clear();
    if (previous !== current) stopTransition?.();
    const lastStack = shownStack;
    const oldView = mounted.get(previous);
    const leaving = animatePages && previous !== current && !reducedMotion?.matches &&
      typeof oldView?.container.animate === "function" ? oldView : undefined;
    try {
      const entering = renderViews(snapshot, leaving);
      if (leaving && entering && !disposed && router.getSnapshot() === snapshot) {
        const direction = lastStack[0] === stack[0] ? (lastStack.includes(current) ? -1 : 1) : 0;
        const rtl = document.defaultView?.getComputedStyle?.(frame).direction === "rtl";
        transitionPages(previous, leaving, entering, rtl ? -direction : direction, fromProgress);
      }
    } finally {
      if (!stopTransition && leaving && mounted.get(previous) !== leaving) leaving.container.remove();
    }
  }

  function sync() {
    if (rendering || disposed) return;
    rendering = true;
    try {
      let snapshot;
      do {
        snapshot = router.getSnapshot();
        render(snapshot);
      } while (!disposed && router.getSnapshot() !== snapshot);
    } finally {
      rendering = false;
    }
  }

  const unsubscribe = router.subscribe(sync);
  let unbindNavigation;
  function unmount() {
    if (disposed) return;
    disposed = true;
    controls.abort();
    preview?.clear();
    unsubscribe();
    stopTransition?.();
    unbindNavigation?.();
    const last = active;
    active = undefined;
    try {
      if (last) mounted.get(last)?.onHide?.();
    } finally {
      frame.remove();
      for (const [route, view] of mounted) removePage(route, view);
    }
  }

  root.append(frame);
  try {
    sync();
    if (hosted && !disposed) unbindNavigation = web?.bindNavigation(router, previewBack);
  } catch (error) {
    unmount();
    throw error;
  }
  return unmount;
}
