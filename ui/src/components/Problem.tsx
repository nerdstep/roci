/** Something that went wrong, if anything did. */
export function Problem({ children }: { children: string | null }) {
  if (!children) return null
  return (
    <p role="alert" className="rounded-lg border border-destructive/40 px-3 py-2 text-sm">
      {children}
    </p>
  )
}
