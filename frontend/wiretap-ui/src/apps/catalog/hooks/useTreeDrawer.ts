// ui/src/apps/catalog/hooks/useTreeDrawer.ts

import { useCallback, useEffect, useLayoutEffect, useRef, useState, type MouseEvent } from "react";
import { useDismiss } from "../../../components/dismiss";
import { focusTreeSearch } from "../components/FindBar";

/** Below this panel width the sidebar is a drawer over the page. */
export const NARROW_PANEL_PX = 720;

/**
 * Whether the panel is too narrow for its sidebar, and the drawer that takes its
 * place. Put `panelRef` and `onPanelMouseDown` on the panel's root.
 */
export function useTreeDrawer(available: boolean) {
  const panelRef = useRef<HTMLDivElement>(null);
  const drawerRef = useRef<HTMLDivElement>(null);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const [narrow, setNarrow] = useState(false);
  const [requested, setRequested] = useState(false);
  const shown = available && narrow;
  const open = shown && requested;

  const show = useCallback(() => setRequested(true), []);
  const close = useCallback(() => setRequested(false), []);
  const toggle = useCallback(() => setRequested((was) => !was), []);

  useLayoutEffect(() => {
    const panel = panelRef.current;
    if (!panel) return;
    // A panel behind another tab measures 0 and keeps the layout it had.
    const measure = (width: number) => {
      if (width > 0) setNarrow(width < NARROW_PANEL_PX);
    };
    measure(panel.getBoundingClientRect().width);
    const observer = new ResizeObserver(([entry]) => measure(entry.contentRect.width));
    observer.observe(panel);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    if (!shown) setRequested(false);
  }, [shown]);

  useDismiss(open, close);

  useEffect(() => {
    if (!open) return;
    focusTreeSearch();
    return () => buttonRef.current?.focus();
  }, [open]);

  // Portalled menus and dialogs reach this handler too, and are not outside.
  const onPanelMouseDown = (e: MouseEvent) => {
    const target = e.target as Node;
    const within = (ref: typeof panelRef | typeof buttonRef) => !!ref.current?.contains(target);
    if (within(panelRef) && !within(drawerRef) && !within(buttonRef)) close();
  };

  return { narrow, open, show, close, toggle, panelRef, drawerRef, buttonRef, onPanelMouseDown };
}
