import { useMemo } from 'react'
import { encode } from 'uqr'

/** A QR code drawn as SVG (dark modules on white, whatever the theme, so scanners read it). */
export function QrCode({
  value,
  label,
  size = 168,
}: {
  value: string
  label: string
  size?: number
}) {
  const { path, modules } = useMemo(() => {
    const qr = encode(value, { ecc: 'M', border: 2 })
    const parts: string[] = []
    qr.data.forEach((row, y) => {
      row.forEach((on, x) => {
        if (on) parts.push(`M${x} ${y}h1v1h-1z`)
      })
    })
    return { path: parts.join(''), modules: qr.size }
  }, [value])
  return (
    <svg
      role="img"
      aria-label={label}
      viewBox={`0 0 ${modules} ${modules}`}
      width={size}
      height={size}
      shapeRendering="crispEdges"
      className="shrink-0 rounded-lg border border-border"
    >
      <rect width={modules} height={modules} fill="#ffffff" />
      <path d={path} fill="#000000" />
    </svg>
  )
}
