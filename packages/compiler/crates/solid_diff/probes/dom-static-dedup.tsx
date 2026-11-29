// Templates deduplicate on their markup; the first registration keeps its name and flag.
export const one = <div class="card">same</div>;
export const two = <div class="card">same</div>;
export const three = <div class='card'>same</div>;
export const other = <div class="card">different</div>;
function again() {
  return <div class="card">same</div>;
}
export const custom = <x-card>same</x-card>;
export const customAgain = <x-card>same</x-card>;
export const lazy = <img src="a.png" loading="lazy" />;
export const lazyAgain = <img src="a.png" loading="lazy" />;
