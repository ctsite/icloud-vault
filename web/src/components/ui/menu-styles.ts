/** Menus, list boxes and dropdowns share one look (vault `.menu`, `.menu-item`). */
export const menuClass =
  'flex flex-col gap-0.5 rounded-[22px] glass-thick p-2 text-popover-foreground outline-none'

export const menuItemClass =
  'relative flex w-full min-h-10 cursor-pointer items-center gap-2.5 rounded-xl border-0 bg-transparent px-2.5 py-1.5 text-left text-[14px] leading-[22px] outline-none select-none data-highlighted:bg-glass-hover data-[state=checked]:font-semibold data-disabled:cursor-not-allowed data-disabled:opacity-50 [&>svg:not([data-size])]:size-[18px]'

export const menuLabelClass = 'px-2.5 pt-1 pb-1 text-[13px] leading-5 text-faint-foreground'

export const menuSeparatorClass = 'mx-2.5 my-1.5 h-px bg-border'
