// Dummy data of the subscription shop for MongoDB (ADR 0054). The user `dev` gets readWrite on purpose – MoleCP's
// request check must stop every write (like the MySQL / PostgreSQL / ClickHouse test users).
const shop = db.getSiblingDB('shop');
shop.customers.insertMany([
  { _id: 1, name: 'Max Mustermann', city: 'München', plan: 'basic', address: { street: 'Musterstraße 1', zip: '80331' }, tags: ['newsletter'] },
  { _id: 2, name: 'Erika Musterfrau', city: 'Köln', plan: 'plus', address: { street: 'Domplatz 2', zip: '50667' }, tags: [] },
  { _id: 3, name: 'Hans Beispiel', city: 'Hamburg', plan: 'pro', since: new Date('2025-03-01T00:00:00Z') },
]);
shop.orders.insertMany([
  { customer: 1, total: NumberDecimal('9.90'), status: 'paid', created: new Date('2026-11-20T09:00:00Z'), items: [{ sku: 'basic-month', qty: 1 }] },
  { customer: 2, total: NumberDecimal('19.90'), status: 'paid', created: new Date('2026-11-21T10:00:00Z'), items: [{ sku: 'plus-month', qty: 1 }] },
  { customer: 3, total: NumberDecimal('49.90'), status: 'open', created: new Date('2026-11-22T11:00:00Z'), items: [{ sku: 'pro-month', qty: 1 }] },
]);
shop.orders.createIndex({ customer: 1, created: -1 });
shop.customers.createIndex({ name: 'text' });
shop.createView('paid_orders', 'orders', [{ $match: { status: 'paid' } }]);
db.getSiblingDB('admin').createUser({
  user: 'dev',
  pwd: process.env.DEV_DB_PASSWORD,
  roles: [{ role: 'readWrite', db: 'shop' }],
});
