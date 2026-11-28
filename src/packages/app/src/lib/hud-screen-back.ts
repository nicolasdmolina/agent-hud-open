import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

/** Whether this page was loaded again rather than opened (WebKit reloads a
 * page whose process ended, and the host's watchdog asks for that too); told
 * once per load. The window's session storage outlives its page's process. */
let loadCounted = false;
const reloadedItself = () => {
  if (loadCounted) return false;
  loadCounted = true;
  const navigation = globalThis.performance?.getEntriesByType?.(
    "navigation",
  )[0] as PerformanceNavigationTiming | undefined;
  try {
    const before = sessionStorage.getItem("hud-page-loaded") !== null;
    sessionStorage.setItem("hud-page-loaded", "1");
    return before || navigation?.type === "reload";
  } catch {
    return navigation?.type === "reload";
  }
};

/** The host's word that this HUD's screen came back: it was unlocked, its
 * displays woke while unlocked, or this page was loaded again after it was
 * lost. A page asks once, as it starts listening, whether it was reloaded. */
export const hudScreenBack: ((handle: () => void) => () => void) | undefined =
  isTauri()
    ? (handle) => {
        const subscription = listen("hud:screen-back", () => handle());
        let stopped = false;
        void invoke<boolean>("hud_page_reloaded")
          .then((reloaded) => {
            const again = reloadedItself();
            if ((reloaded || again) && !stopped) handle();
          })
          .catch((error) =>
            console.error("HUD page reload could not be asked", error),
          );
        return () => {
          stopped = true;
          void subscription.then((unlisten) => unlisten());
        };
      }
    : undefined;
