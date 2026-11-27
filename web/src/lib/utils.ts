import { clsx, type ClassValue } from 'clsx'
import { extendTailwindMerge } from 'tailwind-merge'

/** tailwind-merge, told about this project's type scale and elevations. */
const twMerge = extendTailwindMerge({
  override: {
    theme: {
      text: ['hero', 'figure', 'display', 'xl', 'lg', 'md', 'body', 'sm', 'cap', 'micro'],
    },
  },
  extend: {
    classGroups: {
      shadow: [{ shadow: ['e1', 'e2', 'e3'] }],
    },
  },
})

export function cn(...inputs: ClassValue[]): string {
  return twMerge(clsx(inputs))
}
