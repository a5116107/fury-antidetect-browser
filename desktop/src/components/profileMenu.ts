// SPDX-License-Identifier: AGPL-3.0-or-later
import type { FocusEvent, KeyboardEvent } from "react";

export const profileMenuEvents = {
  onKeyDown(event: KeyboardEvent<HTMLDetailsElement>) {
    const menu = event.currentTarget;
    if (event.key !== "Escape" || !menu.open) return;
    event.preventDefault();
    event.stopPropagation();
    menu.querySelector("summary")?.focus();
    menu.open = false;
  },
  onBlur(event: FocusEvent<HTMLDetailsElement>) {
    // Clicking a checkbox label can briefly leave focus without a target.
    if (event.relatedTarget instanceof Node && !event.currentTarget.contains(event.relatedTarget)) {
      event.currentTarget.open = false;
    }
  },
};
