import { extension, ui, type AccountPage } from "meh";

export default extension<AccountPage>({
  page: {
    async render({ account, get, db }) {
      if (!account.signed_in) {
        return ui.nothing("Not signed in", "Sign in under Settings > Extensions.");
      }
      let rows = await db.query<{ id: number; title: string }>(
        "SELECT id, title FROM items ORDER BY id",
      );
      if (rows.length === 0) {
        const fetched = await get<{ id: number; title: string }[]>("https://acme.dev/items");
        await db.batch(
          fetched.map((item) => ({
            sql: "INSERT INTO items (id, title) VALUES (?1, ?2)",
            params: [item.id, item.title],
          })),
        );
        rows = await db.query<{ id: number; title: string }>(
          "SELECT id, title FROM items ORDER BY id",
        );
      }
      return ui.rows(rows.map((row) => ({ title: row.title })));
    },
  },
});
