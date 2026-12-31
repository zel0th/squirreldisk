//! Titles of the six standard items in the application menu created by winit.
//! Match actions in AppKit, never the previous title, so switching languages
//! is reversible. Dynamic Services items remain owned by macOS.

pub fn titles(code: &str) -> [&'static str; 6] {
    match code {
        "ru" => ["О программе SquirrelDisk", "Службы", "Скрыть SquirrelDisk", "Скрыть остальные", "Показать все", "Завершить SquirrelDisk"],
        "zh" => ["关于 SquirrelDisk", "服务", "隐藏 SquirrelDisk", "隐藏其他", "全部显示", "退出 SquirrelDisk"],
        "hi" => ["SquirrelDisk के बारे में", "सेवाएँ", "SquirrelDisk छिपाएँ", "अन्य छिपाएँ", "सभी दिखाएँ", "SquirrelDisk बंद करें"],
        "es" => ["Acerca de SquirrelDisk", "Servicios", "Ocultar SquirrelDisk", "Ocultar las demás", "Mostrar todo", "Salir de SquirrelDisk"],
        "fr" => ["À propos de SquirrelDisk", "Services", "Masquer SquirrelDisk", "Masquer les autres", "Tout afficher", "Quitter SquirrelDisk"],
        "ar" => ["حول SquirrelDisk", "الخدمات", "إخفاء SquirrelDisk", "إخفاء الأخرى", "إظهار الكل", "إنهاء SquirrelDisk"],
        "bn" => ["SquirrelDisk সম্পর্কে", "সেবা", "SquirrelDisk লুকান", "অন্যগুলো লুকান", "সব দেখান", "SquirrelDisk বন্ধ করুন"],
        "pt" => ["Sobre o SquirrelDisk", "Serviços", "Ocultar SquirrelDisk", "Ocultar outros", "Mostrar tudo", "Encerrar SquirrelDisk"],
        "ur" => ["SquirrelDisk کے بارے میں", "سروسز", "SquirrelDisk چھپائیں", "دیگر چھپائیں", "سب دکھائیں", "SquirrelDisk بند کریں"],
        "id" => ["Tentang SquirrelDisk", "Layanan", "Sembunyikan SquirrelDisk", "Sembunyikan Lainnya", "Tampilkan Semua", "Keluar dari SquirrelDisk"],
        "de" => ["Über SquirrelDisk", "Dienste", "SquirrelDisk ausblenden", "Andere ausblenden", "Alle einblenden", "SquirrelDisk beenden"],
        "ja" => ["SquirrelDisk について", "サービス", "SquirrelDisk を隠す", "ほかを隠す", "すべてを表示", "SquirrelDisk を終了"],
        "mr" => ["SquirrelDisk बद्दल", "सेवा", "SquirrelDisk लपवा", "इतर लपवा", "सर्व दाखवा", "SquirrelDisk बंद करा"],
        "te" => ["SquirrelDisk గురించి", "సేవలు", "SquirrelDisk దాచు", "ఇతర వాటిని దాచు", "అన్నీ చూపించు", "SquirrelDisk మూసివేయి"],
        "tr" => ["SquirrelDisk Hakkında", "Servisler", "SquirrelDisk’i Gizle", "Diğerlerini Gizle", "Tümünü Göster", "SquirrelDisk’ten Çık"],
        "ta" => ["SquirrelDisk பற்றி", "சேவைகள்", "SquirrelDisk ஐ மறை", "மற்றவற்றை மறை", "அனைத்தையும் காண்பி", "SquirrelDisk இலிருந்து வெளியேறு"],
        "vi" => ["Giới thiệu về SquirrelDisk", "Dịch vụ", "Ẩn SquirrelDisk", "Ẩn ứng dụng khác", "Hiển thị tất cả", "Thoát SquirrelDisk"],
        "ko" => ["SquirrelDisk에 관하여", "서비스", "SquirrelDisk 가리기", "기타 가리기", "모두 보기", "SquirrelDisk 종료"],
        "it" => ["Informazioni su SquirrelDisk", "Servizi", "Nascondi SquirrelDisk", "Nascondi altre", "Mostra tutto", "Esci da SquirrelDisk"],
        "fa" => ["دربارهٔ SquirrelDisk", "خدمات", "پنهان کردن SquirrelDisk", "پنهان کردن دیگران", "نمایش همه", "خروج از SquirrelDisk"],
        "pl" => ["SquirrelDisk — informacje", "Usługi", "Ukryj SquirrelDisk", "Ukryj pozostałe", "Pokaż wszystko", "Zakończ SquirrelDisk"],
        "uk" => ["Про SquirrelDisk", "Служби", "Сховати SquirrelDisk", "Сховати інші", "Показати всі", "Завершити SquirrelDisk"],
        "th" => ["เกี่ยวกับ SquirrelDisk", "บริการ", "ซ่อน SquirrelDisk", "ซ่อนแอปอื่น", "แสดงทั้งหมด", "ออกจาก SquirrelDisk"],
        "nl" => ["Over SquirrelDisk", "Voorzieningen", "Verberg SquirrelDisk", "Verberg andere", "Toon alles", "Stop SquirrelDisk"],
        _ => ["About SquirrelDisk", "Services", "Hide SquirrelDisk", "Hide Others", "Show All", "Quit SquirrelDisk"],
    }
}

#[cfg(test)]
mod tests {
    use super::titles;

    #[test]
    fn all_app_languages_have_menu_titles() {
        let english = titles("en");
        for language in crate::i18n::LANGS.iter() {
            let labels = titles(language.code);
            assert!(labels.iter().all(|s| !s.trim().is_empty()), "{}", language.code);
            if language.code != "en" {
                assert_ne!(labels, english, "{}", language.code);
            }
            assert!([0, 2, 5].into_iter().all(|i| labels[i].contains("SquirrelDisk")));
        }
        assert_eq!(titles("unknown"), english);
    }

    #[test]
    fn russian_and_english_switch_without_previous_title() {
        let russian = ["О программе SquirrelDisk", "Службы", "Скрыть SquirrelDisk", "Скрыть остальные", "Показать все", "Завершить SquirrelDisk"];
        let english = ["About SquirrelDisk", "Services", "Hide SquirrelDisk", "Hide Others", "Show All", "Quit SquirrelDisk"];
        assert_eq!(titles("ru"), russian);
        assert_eq!(titles("en"), english);
        assert_eq!(titles("ru"), russian);
        assert_eq!(titles("fr")[5], "Quitter SquirrelDisk");
    }
}
