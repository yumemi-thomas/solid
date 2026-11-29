// An expression-position `<style>` becomes a class map; a ref on one is ignored.
export const styles = <style>.foo { color: red } .bar { color: blue } div { color: green }</style>;

const ignored = () => {};
export const ref = <style ref={ignored}>.baz { color: red }</style>;
