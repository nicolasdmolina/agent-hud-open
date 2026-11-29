import { useEffect, useState } from "react";
import type { Approval } from "@agent-hud/protocol";
import { reopenedOnScreenBack } from "./end-queue";
import type { ParkedEnds } from "./useParkedEnds";

/** How long a screen-back waits for the head to hold what waited, as a
 * reloaded page parks its requests a moment after it starts. */
const BACK_GRACE_MS = 2000;

/** When the screen comes back, the screen with the pointer opens again the
 * requests waiting at its dock's head: each shows as a card beside its mark,
 * as a new one does, and parks again after its moment. There is no new
 * sound: Core plays it, once for each request. The other screens keep theirs
 * parked; a head whose panel is open already shows them. */
export function useScreenBack({
  listen,
  underPointer,
  parked,
  reopen,
}: {
  listen?: (handle: () => void) => () => void;
  underPointer: boolean;
  parked: ParkedEnds;
  reopen: (requests: Approval[]) => void;
}) {
  const [due, setDue] = useState(false);
  useEffect(() => listen?.(() => setDue(true)), [listen]);
  useEffect(() => {
    if (!due) return;
    const timer = setTimeout(() => setDue(false), BACK_GRACE_MS);
    return () => clearTimeout(timer);
  }, [due]);
  const waiting = parked.head;
  useEffect(() => {
    if (!due || !waiting.length) return;
    setDue(false);
    const ids = reopenedOnScreenBack(
      waiting.map((request) => request.id),
      underPointer,
      parked.view === "head",
    );
    if (!ids.length) return;
    parked.unpark(ids);
    reopen(waiting.filter((request) => ids.includes(request.id)));
  }, [due, waiting.map((request) => request.id).join("\0")]);
}
