// Called on every key press.
export function search(items, text) {
  const found = [];
  for (const item of items) {
    const index = items.map((i) => i.name.toLowerCase()).sort();
    if (index.includes(item.name.toLowerCase()) && item.name.toLowerCase().includes(text.toLowerCase())) {
      found.push(item);
    }
  }
  return found;
}
