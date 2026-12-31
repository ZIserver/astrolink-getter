import type { Router } from "./navigation.js";

export type JsonValue = null | boolean | number | string | JsonValue[] | { [key: string]: JsonValue };

export interface SafeAreaInsets {
  top: number;
  right: number;
  bottom: number;
  left: number;
}

export interface AstroboxWebClient {
  readonly ready: Promise<void>;
  /** Publish the current page title and accept host back actions. */
  bindNavigation<Name extends string>(
    router: Router<Name>,
    /** 0 cancels the preview. A committed back changes the route stack. */
    preview?: (progress: number) => void,
  ): () => void;
  request<T = JsonValue>(method: string, payload?: JsonValue): Promise<T>;
  on<T = JsonValue>(topic: string, listener: (payload: T) => void): () => void;
  /** Read the current host safe-area insets in CSS pixels. */
  getSafeArea(): SafeAreaInsets;
  /** Subscribe to host safe-area inset updates. */
  onSafeAreaChange(listener: (insets: SafeAreaInsets) => void): () => void;
  close(): void;
}

export function connectAstroboxWeb(options?: { timeoutMs?: number }): AstroboxWebClient;
