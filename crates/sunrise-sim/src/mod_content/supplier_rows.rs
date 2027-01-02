use super::{EntityType, J};

/// Gives each living mod type its row in `attributes.json`, the table the live attribute maps are
/// built from: its template's supplier with the bases the type declares. Bases are the bits of a
/// double, in hexadecimal.
pub(super) fn add(doc: &mut J, types: &[&EntityType]) -> std::result::Result<(), String> {
    let suppliers = doc.at("entities").ok_or("no entities")?;
    for t in types {
        if suppliers.get(&t.id).is_some() {
            continue;
        }
        // Only a living type has a supplier: an arrow's or a boat's template has no row.
        let Some(mut row) = suppliers.get(&t.template).cloned() else {
            continue;
        };
        for (id, value) in &t.attributes {
            let base = row.get_mut(id).ok_or_else(|| {
                format!("{}: attribute {id} is not one of {}'s", t.id, t.template)
            })?;
            *base = J::Str(format!("{:016x}", value.to_bits()));
        }
        suppliers.set(&t.id, row);
    }
    Ok(())
}

#[cfg(test)]
#[path = "supplier_rows_tests.rs"]
mod tests;
