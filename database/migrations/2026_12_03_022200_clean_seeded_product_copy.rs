use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(
        "UPDATE products
         SET box_details = jsonb_set(
             box_details,
             '{contents}',
             COALESCE(
                 (
                     SELECT jsonb_agg(to_jsonb(replace(elem, ' — ', ': ')) ORDER BY ord)
                     FROM jsonb_array_elements_text(box_details->'contents') WITH ORDINALITY AS t(elem, ord)
                 ),
                 '[]'::jsonb
             )
         )
         WHERE box_details IS NOT NULL
           AND jsonb_typeof(box_details->'contents') = 'array'
           AND (box_details->'contents')::text LIKE '% — %'",
    )
    .statement()
    .await?;

    tx.query(
        "UPDATE products
         SET description = 'Six Murray Grey beef sausages.'
         WHERE slug = 'sausage-packs-6'
           AND description = 'Six premium beef sausages.'",
    )
    .statement()
    .await?;

    tx.query(
        "UPDATE products
         SET description = 'Murray Grey porterhouse steak.'
         WHERE slug = 'porterhouse'
           AND description = 'Premium porterhouse steak.'",
    )
    .statement()
    .await?;

    tx.query(
        "UPDATE products
         SET description = '500g pack of Murray Grey beef mince.'
         WHERE slug = 'beef-mince-500g'
           AND description = 'Versatile Murray Grey beef mince.'",
    )
    .statement()
    .await?;

    tx.query(
        "UPDATE products
         SET description = 'Great for stock, broth or pet bones.'
         WHERE slug = 'beef-bones-2kg'
           AND description = 'Great for stock, broth, or pet bones.'",
    )
    .statement()
    .await?;

    tx.query(
        "UPDATE products
         SET description = 'Flat-fee evening delivery within 60km of Ballarat.'
         WHERE slug = 'delivery-fee'
           AND description = 'Flat fee delivery to your door in the Ballarat region.'",
    )
    .statement()
    .await?;

    Ok(())
}
