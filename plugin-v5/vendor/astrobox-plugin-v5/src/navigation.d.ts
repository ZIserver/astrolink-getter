export type RouteParams = Readonly<Record<string, string>>;

export interface RouteDefinition {
  /** Defaults to the registered name. */
  title?: string;
  /** Registers this route as a tab with the given label. */
  tab?: string;
}

export interface RouteEntry<Name extends string = string> {
  readonly name: Name;
  readonly title: string;
  readonly isTab: boolean;
  readonly params: RouteParams;
}

export interface NavigationSnapshot<Name extends string = string> {
  readonly stack: readonly RouteEntry<Name>[];
  readonly current: RouteEntry<Name>;
  readonly canGoBack: boolean;
}

export interface Router<Name extends string = string> {
  readonly tabs: readonly { readonly name: Name; readonly label: string }[];
  getSnapshot(): NavigationSnapshot<Name>;
  /** Subscribe to changes. Read the current value with getSnapshot(). */
  subscribe(listener: () => void): () => void;
  navigateTo(name: Name, params?: RouteParams): boolean;
  redirectTo(name: Name, params?: RouteParams): boolean;
  navigateBack(delta?: number): boolean;
  reLaunch(name: Name, params?: RouteParams): boolean;
  switchTab(name: Name): boolean;
}

export function createRouter<Routes extends Record<string, RouteDefinition>>(options: {
  routes: Routes;
  initialRoute: Extract<keyof Routes, string>;
}): Router<Extract<keyof Routes, string>>;
