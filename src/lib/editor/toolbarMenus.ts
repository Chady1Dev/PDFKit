/** Open state of the toolbar's popups. Several can be open at once. */
export interface ToolbarMenus {
  shape: boolean;
  eraser: boolean;
  style: boolean;
  zoom: boolean;
  highlighter: boolean;
  /** Closed by its own backdrop, not by `closeMenusOutside`. */
  save: boolean;
}

export const closedMenus: ToolbarMenus = {
  shape: false,
  eraser: false,
  style: false,
  zoom: false,
  highlighter: false,
  save: false,
};

/** Elements that hold a menu together with its button. */
const containers: [keyof ToolbarMenus, string][] = [
  ["shape", "#shape-dropdown-container"],
  ["eraser", "#eraser-dropdown-container"],
  ["style", "#style-popover-container"],
  ["zoom", "#zoom-dropdown-container"],
  ["highlighter", "#highlighter-dropdown-container"],
];

/** Closes every menu that was not clicked. Returns the same object when nothing changes. */
export function closeMenusOutside(target: Element, menus: ToolbarMenus): ToolbarMenus {
  const toClose = containers.filter(([name, selector]) => menus[name] && !target.closest(selector));
  if (toClose.length === 0) return menus;
  const next = { ...menus };
  for (const [name] of toClose) next[name] = false;
  return next;
}
