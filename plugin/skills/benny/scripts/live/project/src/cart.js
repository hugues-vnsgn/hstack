export function cartTotal(items) {
  return items.map((i) => i.price * i.qty).reduce((a, b) => a + b);
}
export function removeItem(items, id) {
  return items.filter((i) => i.id !== id);
}
