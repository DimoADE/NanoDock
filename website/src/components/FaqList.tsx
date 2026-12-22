export function FaqList({
  title,
  items,
}: {
  title: string;
  items: readonly { q: string; a: string }[];
}) {
  return (
    <section
      id="faq"
      className="border-t border-[color:var(--line)] px-4 py-20 md:py-28"
    >
      <div className="mx-auto max-w-4xl">
        <h2 className="text-center text-3xl font-semibold tracking-tight sm:text-4xl md:text-[2.75rem] md:leading-[1.12]">
          {title}
        </h2>
        <div className="mt-10 divide-y divide-[color:var(--line)] border-y border-[color:var(--line)]">
          {items.map((item, idx) => (
            <details key={item.q} open={idx === 0} className="group py-5">
              <summary className="flex cursor-pointer list-none items-center justify-between gap-4 text-left text-base font-semibold text-ink transition-colors hover:text-[color:var(--accent)] sm:text-lg [&::-webkit-details-marker]:hidden">
                <span>{item.q}</span>
                <span
                  aria-hidden
                  className="flex h-7 w-7 shrink-0 items-center justify-center rounded-md border border-[color:var(--line)] bg-surface font-micro text-sm text-ink-muted transition-transform duration-200 group-open:rotate-45 group-open:text-ink"
                >
                  +
                </span>
              </summary>
              <p className="mt-3.5 max-w-[72ch] text-sm leading-relaxed text-ink-muted sm:text-base">
                {item.a}
              </p>
            </details>
          ))}
        </div>
      </div>
    </section>
  );
}
