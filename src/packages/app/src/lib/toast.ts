import type { toast as sonnerToast } from "sonner";

/** Shows a toast through sonner, loaded on first use: only the Settings and
 * Statistics windows mount a Toaster, and their chunk loads sonner with it,
 * so the HUD window starts without it. Toasts keep the order they were
 * asked in. */
export function showToast(
  kind: "error" | "warning",
  ...args: Parameters<typeof sonnerToast.error>
) {
  void import("sonner").then(({ toast }) => toast[kind](...args));
}
