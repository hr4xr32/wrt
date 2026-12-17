//! `controls` defines category fields for the CMS and listing validation; `panel` prepares a search tab for SSR.
use super::*;

pub(super) fn controls(info: &Data) -> Vec<Data> {
    let vehicle = info.flag("vehicle");
    let mut controls = Vec::new();
    let mut add = |key: &str, label: &str, kind: &str, compact: bool, options: Data| {
        let settings = &info["form_settings"][key];
        let default = if compact { "basic" } else { "extra" };
        let place = settings["place"].as_str().unwrap_or(default);
        controls.push(
            json!({"key":key,"label":label,"kind":kind,"place":place,"default":default,
            "required":settings.flag("required"),"options":options}),
        );
    };
    add(
        "make",
        if vehicle { "Марка" } else { "Бренд" },
        "text",
        true,
        Data::Null,
    );
    add("model", "Модель", "text", true, Data::Null);
    let fields = &info["fields"];
    let mut attributes = fields.as_object().into_iter().flatten().collect::<Vec<_>>();
    let order = [
        "Поколение",
        "Коробка",
        "Двигатель",
        "Объём, л",
        "Привод",
        "Вид",
        "Сезон",
        "Ширина",
        "Профиль",
        "Диаметр R",
        "Раздел",
        "Артикул",
        "OEM",
        "Услуга",
        "Кузов",
        "Цвет",
        "Документы",
        "ДТП и повреждения",
        "Руль",
        "Мощность, л.с.",
        "Страна марки",
        "Наличие",
        "Владельцев",
        "Обмен",
        "Сертификация",
    ];
    attributes.sort_by_key(|(name, _)| {
        order
            .iter()
            .position(|value| value == name)
            .unwrap_or(order.len())
    });
    for (name, format) in attributes {
        let key = format!("f_{name}");
        let kind = match name.as_str() {
            "Цвет" if format == "text" => "color",
            "Руль" if format.is_array() => "segments",
            "Обмен" | "Сертификация" if format == &json!(["Да", "Нет"]) => {
                "check"
            }
            "Объём, л" | "Мощность, л.с." if format == "number" => "range",
            _ if format.is_array() => "select",
            _ => format.as_str().unwrap_or("text"),
        };
        add(
            &key,
            name,
            kind,
            order[..14].contains(&name.as_str()),
            format.clone(),
        );
    }
    add("price", "Цена, ₽", "range", true, Data::Null);
    if vehicle {
        add("year", "Год", "range", true, Data::Null);
        add("km", "Пробег, км", "range", false, Data::Null);
    }
    add("photo", "С фото", "check", true, Data::Null);
    add("city", "Город", "text", !vehicle, Data::Null);
    add("seller_type", "Продавец", "seller", false, Data::Null);
    add("q", "Ключевые слова", "text", !vehicle, Data::Null);
    let first = [
        "make",
        "model",
        "f_Поколение",
        "price",
        "year",
        "f_Коробка",
        "f_Двигатель",
        "f_Объём, л",
        "f_Привод",
        "photo",
    ];
    controls.sort_by_key(|field| {
        first
            .iter()
            .position(|key| *key == field.text("key"))
            .unwrap_or(first.len())
    });
    controls
}

pub(super) fn panel(info: &Data, filters: &Data) -> Data {
    let fields = controls(info);
    let advanced = fields.iter().any(|field| field["place"] == "extra");
    let alternative = filters.text("category") == "cars"
        && ["make", "model", "f_Поколение"].iter().all(|key| {
            fields.iter().any(|field| {
                field.text("key") == *key && field["place"] == "basic" && field["kind"] == "text"
            })
        });
    json!({"filters":filters,"root":info.text("root_slug"),"fields":fields,"advanced":advanced,"alternative":alternative})
}

pub(super) fn validate(info: &Data) -> Result<()> {
    let controls = controls(info);
    let rules = &info["field_rules"];
    for (target, rule) in rules.as_object().into_iter().flatten() {
        let mut source = target.as_str();
        let mut seen = std::collections::HashSet::new();
        while let Some(condition) = rules.get(source) {
            if !seen.insert(source) || info["fields"][source].is_null() {
                return Err(bad(
                    "Проверьте зависимости характеристик: неизвестное поле или цикл",
                ));
            }
            source = condition.text("field");
        }
        if info["fields"][source].is_null()
            || !rule["in"]
                .as_array()
                .is_some_and(|values| values.iter().all(Data::is_string))
        {
            return Err(bad("Проверьте исходное поле и список значений условия"));
        }
    }
    let find = |key: &str| controls.iter().find(|field| field.text("key") == key);
    for (key, setting) in info["form_settings"].as_object().into_iter().flatten() {
        if !(find(key).is_some() || key == "description" || key == "vin" && info.flag("vehicle"))
            || !matches!(setting.text("place"), "basic" | "extra" | "off")
            || !setting["required"].is_boolean()
            || setting.flag("required") && matches!(key.as_str(), "q" | "seller_type")
        {
            return Err(bad(&format!("Проверьте настройки поля «{key}»")));
        }
    }
    for field in &controls {
        let key = field.text("key");
        let parent = match key {
            "model" => "make".to_owned(),
            "f_Поколение" => "model".to_owned(),
            _ => {
                let Some(name) = key.strip_prefix("f_") else {
                    continue;
                };
                let rule = &info["field_rules"][name];
                if rule.is_null() {
                    continue;
                }
                format!("f_{}", rule.text("field"))
            }
        };
        let Some(source) = find(&parent) else {
            return Err(bad("Нет исходного поля для условия"));
        };
        if field["place"] != "off"
            && (source["place"] == "off" || field["place"] == "basic" && source["place"] == "extra")
        {
            return Err(bad(&format!(
                "«{}» должно быть доступно не позже «{}»",
                source.text("label"),
                field.text("label")
            )));
        }
    }
    Ok(())
}

pub(super) fn required(info: &Data, data: &Data, attrs: &Data, has_photo: bool) -> Result<()> {
    if (info["form_settings"]["model"].flag("required")
        || info["form_settings"]["f_Поколение"].flag("required"))
        && data.text("make").is_empty()
    {
        return Err(bad("Сначала укажите марку"));
    }
    if info["form_settings"]["f_Поколение"].flag("required") && data.text("model").is_empty()
    {
        return Err(bad("Сначала укажите модель"));
    }
    'settings: for (key, setting) in info["form_settings"].as_object().into_iter().flatten() {
        if !setting.flag("required") {
            continue;
        }
        let (title, missing) = match key.as_str() {
            "photo" => ("Фото", !has_photo),
            "description" => ("Описание", data.text(key).is_empty()),
            "vin" => ("VIN", data.text(key).is_empty()),
            "km" => ("Пробег", data.number(key).is_none()),
            "make" => ("Марка", data.text(key).is_empty()),
            "model" => ("Модель", data.text(key).is_empty()),
            _ => {
                let Some(name) = key.strip_prefix("f_") else {
                    continue;
                };
                let mut source = name;
                let mut seen = std::collections::HashSet::new();
                while let Some(rule) = info["field_rules"].get(source) {
                    if !seen.insert(source) {
                        return Err(bad("Циклическая зависимость характеристик"));
                    }
                    source = rule.text("field");
                    if let Some(allowed) = rule["in"].as_array()
                        && !allowed.is_empty()
                        && !allowed.contains(&attrs[source])
                    {
                        continue 'settings;
                    }
                }
                (name, attrs.text(name).is_empty())
            }
        };
        if missing {
            return Err(bad(&format!("Заполните обязательное поле «{title}»")));
        }
    }
    Ok(())
}
