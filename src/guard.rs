//! Anti-fraud, prohibited-goods and anti-spam content checks for listings and chat messages.
use super::*;

const PROHIBITED_LISTING_TERMS: &[&str] = &[
    "поддельный птс",
    "поддельные права",
    "поддельный стс",
    "скрутка пробега",
    "коррекция пробега",
    "смотать пробег",
    "перебитый vin",
    "перебитый вин",
    "двойник документы",
    "планка птс",
    "купить оружие",
    "боеприпасы",
    "наркотики",
    "закладки",
];

const PHISHING_MESSAGE_TERMS: &[&str] = &[
    "http:",
    "https:",
    "www.",
    "t.me/",
    "wa.me/",
    "bit.ly/",
    "clck.ru/",
    "vk.cc/",
    "код из смс",
    "код подтверждения",
    "данные карты",
    "cvv",
    "cvc",
    "три цифры на обороте",
    "переведите предоплату на карту",
    "оплата по ссылке",
];

/// Reject prohibited goods, illegal document services and phishing links in listings.
pub(super) fn check_listing(title: &str, description: &str) -> Result<()> {
    let combined = format!("{title} {description}").to_lowercase();
    if PROHIBITED_LISTING_TERMS
        .iter()
        .any(|term| combined.contains(term))
    {
        return Err(bad(
            "Объявление отклонено антифрод-фильтром: запрещённые товары или услуги",
        ));
    }
    if ["t.me/", "wa.me/", "bit.ly/", "clck.ru/"]
        .iter()
        .any(|term| combined.contains(term))
    {
        return Err(bad("Уберите сокращённые и сторонние ссылки из описания"));
    }
    Ok(())
}

/// Reject phishing links, card/SMS code requests and spam bursts in chat messages.
pub(super) fn check_message(body: &str) -> Result<()> {
    if body.len() > 6000 {
        return Err(bad("Уберите ссылки, запросы кодов и длинные сообщения"));
    }
    let lower = body.to_lowercase();
    if PHISHING_MESSAGE_TERMS
        .iter()
        .any(|term| lower.contains(term))
    {
        return Err(bad("Уберите ссылки, запросы кодов и длинные сообщения"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_prohibited_listings_and_allows_normal() {
        assert!(check_listing("Toyota Camry 2020", "Отличное состояние, один владелец").is_ok());
        assert!(check_listing("Скрутка пробега быстро", "Выезд по городу").is_err());
        assert!(check_listing("Продам авто", "Пишите в t.me/scam_bot").is_err());
    }

    #[test]
    fn blocks_phishing_and_sms_code_scams_in_chat() {
        assert!(check_message("Добрый день! Можно посмотреть авто сегодня в 18:00?").is_ok());
        assert!(check_message("Перейдите по https://fake-bank.test для оплаты").is_err());
        assert!(check_message("Пришлите cvv и код из смс").is_err());
        assert!(check_message("Пишите сюда wa.me/79990000000").is_err());
    }
}
