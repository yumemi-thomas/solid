render(()=><p/>)
import{render}from"@solidjs/web"/*@refresh reload*/
// solid-fuzz finding (seeds 0x1-0x8): with fixRender and `@refresh reload`, a render call that
// starts the module: legacy finds render calls by where they start, so the generated decline
// (spanned at 0) is fixed as one too. The call must stay at offset 0.
