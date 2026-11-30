// solid-fuzz seed 0x5eed, iteration 1751 (shrunk): an SSR declarator's temps are declared before its statement.
// An intended difference: docs/simplification.md step 16.
export function r(){const h=<view a={s&<b/>}>{}</view>satisfies t,i=<text>{}</text>,j=(<view>{<u>{}</u>}</view>)}
