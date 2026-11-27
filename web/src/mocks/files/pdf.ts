/**
 * A small PDF for the mock's previews: a few A4 pages, each with a title,
 * its page number and ruled lines, in the standard Helvetica font (nothing
 * embedded). Only ASCII text, as the standard fonts encode it.
 */

function ascii(text: string): string {
  return text.replace(/[^\x20-\x7e]/g, '?').replace(/([\\()])/g, '\\$1')
}

function pageContent(title: string, page: number, pages: number): string {
  const lines: string[] = [
    'BT /F1 22 Tf 64 760 Td (' + ascii(title) + ') Tj ET',
    'BT /F1 11 Tf 64 736 Td (' + ascii(`Page ${page} of ${pages}`) + ') Tj ET',
    '0.75 0.78 0.80 RG 0.8 w',
  ]
  for (let i = 0; i < 26; i += 1) {
    const y = 700 - i * 22
    const end = i % 7 === 6 ? 330 : 531
    lines.push(`64 ${y} m ${end} ${y} l S`)
  }
  return lines.join('\n')
}

/** The bytes of a PDF of `pages` pages titled `title`. */
export function samplePdf(title: string, pages: number): Uint8Array<ArrayBuffer> {
  const objects: string[] = []
  // 1: catalog, 2: pages, 3: font; then per page a page and its content.
  const kids: string[] = []
  for (let p = 0; p < pages; p += 1) kids.push(`${4 + p * 2} 0 R`)
  objects.push('<< /Type /Catalog /Pages 2 0 R >>')
  objects.push(`<< /Type /Pages /Kids [${kids.join(' ')}] /Count ${pages} >>`)
  objects.push('<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>')
  for (let p = 0; p < pages; p += 1) {
    const content = pageContent(title, p + 1, pages)
    objects.push(
      `<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 3 0 R >> >> /Contents ${5 + p * 2} 0 R >>`,
    )
    objects.push(`<< /Length ${content.length} >>\nstream\n${content}\nendstream`)
  }
  let out = '%PDF-1.4\n'
  const offsets: number[] = []
  objects.forEach((body, i) => {
    offsets.push(out.length)
    out += `${i + 1} 0 obj\n${body}\nendobj\n`
  })
  const xref = out.length
  out += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n`
  for (const offset of offsets) out += `${String(offset).padStart(10, '0')} 00000 n \n`
  out += `trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`
  return new TextEncoder().encode(out)
}
