import { lazy, useState, type ComponentProps, type ComponentType } from "react";
import type * as DesktopWindows from "./DesktopWindows";

/** The Settings and Statistics windows' views. The HUD and picture windows
 * never load them. */
export interface WindowViews {
  Settings: ComponentType<ComponentProps<typeof DesktopWindows.Settings>>;
  Statistics: ComponentType<ComponentProps<typeof DesktopWindows.Statistics>>;
}

let loaded: WindowViews | undefined;
const load = () =>
  import("./DesktopWindows").then((module) => (loaded = module));
const lazyViews: WindowViews = {
  Settings: lazy(() => load().then((module) => ({ default: module.Settings }))),
  Statistics: lazy(() =>
    load().then((module) => ({ default: module.Statistics })),
  ),
};

/** Loads the view this window opens with, so its first render does not
 * suspend: React holds back a Suspense boundary's reveal by 300 ms. A load
 * that fails is left to the window's lazy view to retry and report. */
export function preloadWindow(): Promise<void> {
  const parameters = new URLSearchParams(location.search);
  if (parameters.get("surface") || parameters.get("window") === "mark")
    return Promise.resolve();
  return load().then(
    () => undefined,
    () => undefined,
  );
}

/** The window views, fixed for the component's life: loaded ones render at
 * once; before they load, lazy ones suspend. */
export function useWindowViews(): WindowViews {
  const [views] = useState(() => loaded ?? lazyViews);
  return views;
}
