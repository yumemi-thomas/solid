// solid-fuzz finding (seed 0xb4, iterations 3498, 83937, 94570): a `<select>` with several
// `value` attributes whose last is a runtime value panicked in SSR. The selection read the last,
// and the markup wrote it too. A bound select now leaves out every `value` attribute and reads
// the last, as if the earlier ones were not written.
export const a = <select value={0} value={(() => {})} />;
export const b = <select value={x} value={y}><option value="1" /></select>;
