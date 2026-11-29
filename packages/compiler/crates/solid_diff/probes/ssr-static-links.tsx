// Anchors that get no link-claim hole: no `href`, an empty or non-HTTP one, a static target, a
// download, `rel="external"`, an author's `aria-current`.
export const none = <a name="top">top</a>;
export const empty = <a href="">empty</a>;
export const bare = <a href>bare</a>;
export const mail = <a href="mailto:me@example.com">mail</a>;
export const tel = <a href="TEL:123">tel</a>;
export const target = <a href="/x" target="_blank">target</a>;
export const download = <a href="/file" download>download</a>;
export const external = <a href="https://example.com" rel="noopener external">external</a>;
export const current = <a href="/here" aria-current="page">current</a>;
export const omitted = <a href={false} title="t">omitted</a>;
