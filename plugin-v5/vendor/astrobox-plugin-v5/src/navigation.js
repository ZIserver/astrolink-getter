const ROUTE_NAME = /^[A-Za-z0-9_-]+$/;
const EMPTY_PARAMS = Object.freeze({});

function copyParams(params) {
  if (params === undefined) return EMPTY_PARAMS;
  if (Object.prototype.toString.call(params) !== "[object Object]") {
    throw new TypeError("Route params must be an object of string values");
  }
  const entries = Object.entries(params);
  if (entries.some(([, value]) => typeof value !== "string")) {
    throw new TypeError("Route params must be an object of string values");
  }
  return Object.freeze(Object.fromEntries(entries));
}

/** Create a mini-program page stack with no dependency on the browser or host. */
export function createRouter({ routes, initialRoute }) {
  const definitions = new Map();
  const tabs = [];
  for (const [name, definition] of Object.entries(routes)) {
    if (!ROUTE_NAME.test(name)) throw new TypeError(`Invalid route name: ${name}`);
    const { title = name, tab } = definition;
    if (typeof title !== "string" || !title.trim()) {
      throw new TypeError(`Route title must be a non-empty string: ${name}`);
    }
    if (tab !== undefined) {
      if (typeof tab !== "string" || !tab.trim()) {
        throw new TypeError(`Tab label must be a non-empty string: ${name}`);
      }
      tabs.push(Object.freeze({ name, label: tab }));
    }
    definitions.set(name, { name, title, isTab: tab !== undefined });
  }

  function resolve(name) {
    const definition = definitions.get(name);
    if (!definition) throw new RangeError(`Unknown route: ${String(name)}`);
    return definition;
  }

  function open(definition, params) {
    return Object.freeze({ ...definition, params: copyParams(params) });
  }

  function makeSnapshot(stack) {
    return Object.freeze({
      stack: Object.freeze(stack),
      current: stack.at(-1),
      canGoBack: stack.length > 1,
    });
  }

  let snapshot = makeSnapshot([open(resolve(initialRoute))]);
  const changes = new EventTarget();

  function setStack(stack) {
    snapshot = makeSnapshot(stack);
    changes.dispatchEvent(new Event("change"));
    return true;
  }

  function openNonTab(name, params) {
    const definition = resolve(name);
    if (definition.isTab) throw new RangeError(`Use switchTab or reLaunch for tab route: ${name}`);
    return open(definition, params);
  }

  return Object.freeze({
    tabs: Object.freeze(tabs),
    getSnapshot: () => snapshot,
    subscribe(listener) {
      if (typeof listener !== "function") throw new TypeError("Listener must be a function");
      const notify = () => listener();
      changes.addEventListener("change", notify);
      return () => changes.removeEventListener("change", notify);
    },
    navigateTo(name, params) {
      const entry = openNonTab(name, params);
      return setStack([...snapshot.stack, entry]);
    },
    redirectTo(name, params) {
      const entry = openNonTab(name, params);
      return setStack([...snapshot.stack.slice(0, -1), entry]);
    },
    navigateBack(delta = 1) {
      if (!Number.isSafeInteger(delta) || delta < 1) {
        throw new RangeError("navigateBack delta must be a positive safe integer");
      }
      if (!snapshot.canGoBack) return false;
      return setStack(snapshot.stack.slice(0, Math.max(1, snapshot.stack.length - delta)));
    },
    reLaunch(name, params) {
      return setStack([open(resolve(name), params)]);
    },
    switchTab(name) {
      if (arguments.length > 1) throw new TypeError("switchTab takes only a route name");
      const definition = resolve(name);
      if (!definition.isTab) throw new RangeError(`Route is not a tab: ${name}`);
      const root = snapshot.stack[0];
      if (root.name === name) {
        return snapshot.canGoBack ? setStack([root]) : false;
      }
      return setStack([open(definition)]);
    },
  });
}
