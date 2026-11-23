/** Menus, list boxes and dropdowns share one look (vault `.menu`, `.menu-item`). */
export const menuClass =
  'flex flex-col gap-0.5 rounded-[10px] border border-border bg-popover p-1.5 text-popover-foreground shadow-e2 outline-none'

export const menuItemClass =
  'relative flex w-full min-h-9 cursor-pointer items-center gap-2.5 rounded-md border-0 bg-transparent px-2.5 py-1.5 text-left text-[14px] leading-[22px] outline-none select-none data-highlighted:bg-muted data-[state=checked]:font-semibold data-disabled:cursor-not-allowed data-disabled:opacity-50 [&>svg:not([data-size])]:size-[18px]'

export const menuLabelClass = 'px-2.5 pt-1 pb-1 text-[13px] leading-5 text-faint-foreground'

export const menuSeparatorClass = '-mx-1.5 my-1 h-px bg-border'
