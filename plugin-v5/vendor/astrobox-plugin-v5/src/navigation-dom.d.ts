import type { RouteEntry, Router } from "./navigation.js";
import type { AstroboxWebClient } from "./web.js";

export interface NavigationPageLifecycle {
  onShow?: () => void;
  onHide?: () => void;
  onUnload?: () => void;
}

export type NavigationPage<Name extends string, Current extends Name = Name> = (context: {
  container: HTMLElement;
  route: RouteEntry<Current>;
  router: Router<Name>;
}) => void | (() => void) | NavigationPageLifecycle;

export interface NavigationDomOptions<Name extends string> {
  pages: { [Current in Name]: NavigationPage<Name, Current> };
  /** The existing web client used to connect the router to the AstroBox title bar. */
  web?: Pick<AstroboxWebClient, "bindNavigation">;
  /** Hide the local preview header and optional page actions. */
  showHeader?: boolean;
  showTabBar?: boolean;
  tabIcons?: Partial<Record<Name, { src: string; selectedSrc?: string }>>;
  tabBarAppearance?: {
    /** Show the selected tab icon's background. Defaults to true. */
    iconBackground?: boolean;
    /** Show the background on pointer hover. Defaults to true. */
    hoverBackground?: boolean;
  };
  /** Animate route changes. Defaults to true and respects reduced motion. */
  animatePages?: boolean;
  /** Trailing actions in local preview, or an actions row inside the hosted page. */
  headerActions?: HTMLElement;
  backLabel?: string;
  tabBarLabel?: string;
}

/** Returns a function that detaches the renderer and disposes its mounted pages. */
export function mountNavigation<Name extends string>(
  root: HTMLElement,
  router: Router<Name>,
  options: NavigationDomOptions<Name>,
): () => void;
