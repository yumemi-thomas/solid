// A non-ASCII prefix before `<style>`: the hash takes a UTF-16 column (and the UTF-16 parse route).
const greeting = "héllo wörld — ✓";
export function View() @{ <><span>{greeting}</span>✓ <style>.x { content: "é" }</style><b class="x" /></> }
