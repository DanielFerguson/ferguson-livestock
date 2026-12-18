use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("awards", |table| {
            table.id();
            table.string("category").length(12);
            table.string("animal").length(100).nullable();
            table.string("event").length(120);
            table.small_integer("year");
            table.string("title").length(160);
            table.boolean("featured").default(false);
            table.timestamps();
        })
        .await?;

    tx.query(
        "ALTER TABLE awards ADD CONSTRAINT awards_category_check CHECK (
            (category = 'animal' AND animal IS NOT NULL AND trim(animal) <> '') OR
            (category IN ('group', 'handler') AND animal IS NULL AND NOT featured)
        )",
    )
    .statement()
    .await?;

    tx.query(
        "CREATE UNIQUE INDEX awards_unique_result
         ON awards (category, lower(coalesce(animal, '')), lower(event), year, lower(title))",
    )
    .statement()
    .await?;

    tx.query(
        "INSERT INTO awards (category, animal, event, year, title, featured, created_at, updated_at)
         SELECT *, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP FROM (VALUES
            ('animal', 'Wattledene Dawn', 'Sale Show', 2023, 'Champion Murray Grey Female', false),
            ('animal', 'Wattledene Dawn', 'Clunes Show', 2024, 'Reserve Champion Murray Grey Female', false),
            ('animal', 'Wattledene Dawn', 'Beaufort Show', 2024, 'Reserve Champion Murray Grey Female', false),
            ('animal', 'Wattledene Lilac', 'Sale Show', 2023, 'Reserve Champion Murray Grey Female', false),
            ('animal', 'Wattledene Lilac', 'Melbourne Royal', 2024, 'Reserve Champion Senior Murray Grey Female', false),
            ('animal', 'Wattledene Hovea', 'Bellarine Show', 2025, 'Reserve Champion Senior Interbreed Female', false),
            ('animal', 'Ferguson Uno', 'Geelong Royal', 2024, 'Junior Champion Murray Grey Female', false),
            ('animal', 'Ferguson Uno', 'Whittlesea Show', 2024, 'Junior Champion Murray Grey Female', false),
            ('animal', 'Ferguson Uno', 'Clunes Show', 2024, 'Champion Murray Grey Female', false),
            ('animal', 'Ferguson Uno', 'Beaufort Show', 2024, 'Champion Murray Grey Female', false),
            ('animal', 'Ferguson Uno', 'Beaufort Show', 2024, 'Supreme Interbreed Female', false),
            ('animal', 'Ferguson Uno', 'Beaufort Show', 2024, 'Supreme Interbreed Exhibit', true),
            ('animal', 'Ferguson Vibrant Dawn', 'Bellarine Show', 2025, 'Reserve Champion Junior Interbreed Female', false),
            ('animal', 'Ferguson Vibrant Dawn', 'Stud Beef Handlers Camp', 2025, 'Reserve Champion Junior Interbreed Female', false),
            ('animal', 'Ferguson Vaquero', 'Geelong Royal', 2025, 'Champion Murray Grey Bull', false),
            ('animal', 'Ferguson Vaquero', 'Geelong Royal', 2025, 'Supreme Murray Grey Exhibit', false),
            ('animal', 'Ferguson Vaquero', 'Ballarat Show', 2025, 'Reserve Champion Murray Grey Bull', false),
            ('animal', 'Ferguson Vaquero', 'Clunes Show', 2025, 'Champion Murray Grey Bull', false),
            ('animal', 'Ferguson Vaquero', 'Clunes Show', 2025, 'Supreme Interbreed Bull', true),
            ('animal', 'Ferguson Vaquero', 'Beaufort Show', 2025, 'Champion Murray Grey Bull', false),
            ('animal', 'Ferguson Vaquero', 'Bellarine Show', 2026, 'Champion Murray Grey Bull', false),
            ('animal', 'Ferguson Vaquero', 'Bellarine Show', 2026, 'Supreme Interbreed Bull', false),
            ('animal', 'Ferguson Vaquero', 'Stud Beef Handlers Camp', 2026, 'Supreme Interbreed Bull', false),
            ('animal', 'Ferguson Vaquero', 'Melbourne Royal', 2026, 'Reserve Champion Senior Murray Grey Bull', false),
            ('animal', 'Ferguson Vaquero', 'Ballarat Show', 2026, 'Champion Murray Grey Bull', false),
            ('animal', 'Ferguson Vaquero', 'Clunes Show', 2026, 'Supreme Interbreed Bull', true),
            ('animal', 'Ferguson Vaquero', 'Beaufort Show', 2026, 'Champion Murray Grey Bull', false),
            ('animal', 'Ferguson Vaquero', 'Beaufort Show', 2026, 'Supreme Interbreed Bull', false),
            ('animal', 'Ferguson Wait Till Dawn', 'Bellarine Show', 2026, 'Reserve Champion Murray Grey Female', false),
            ('animal', 'Ferguson Wait Till Dawn', 'Clunes Show', 2026, 'Champion Murray Grey Female', false),
            ('animal', 'Ferguson Wait Till Dawn', 'Beaufort Show', 2026, 'Champion Murray Grey Female', false),
            ('handler', NULL, 'Whittlesea Show', 2024, 'Champion Over 25 years Handler', false),
            ('handler', NULL, 'Whittlesea Show', 2024, 'Grand Champion Handler', false),
            ('handler', NULL, 'Beaufort Show', 2024, 'Champion Over 25 years Handler', false),
            ('handler', NULL, 'Beaufort Show', 2025, 'Champion Over 25 years Handler', false),
            ('group', NULL, 'Bellarine Show', 2026, 'Supreme Interbreed Group of 3', false),
            ('group', NULL, 'Bellarine Show', 2026, 'Supreme Interbreed Group of 2', false),
            ('group', NULL, 'Clunes Show', 2026, 'Supreme Interbreed Group of 2', false),
            ('group', NULL, 'Beaufort Show', 2026, 'Supreme Interbreed Group of 2', false)
         ) AS results",
    )
    .statement()
    .await?;

    Ok(())
}
