# Gallery+

[English](README.md)

Windows için hızlı bir fotoğraf gezgini. Klasörlerinizde gezin, beğendiğiniz fotoğraflara kalp koyun, en çok kullandığınız
klasörleri en üste sabitleyin ve her Fujifilm fotoğrafının film simülasyonu ayarlarını görün.

**[Gallery+'ı Windows için indirin](../../releases/latest/download/GalleryPlusSetup.exe)** ve [nasıl kurulacağına](#kurulum) bakın.

![Gün gün sıralanmış bir klasör; favorilerde ve klasörlerin küçük resimlerinde kalpler, sağda seçili fotoğrafın ayarları](docs/folder.png)

Uygulamanın arayüzü İngilizcedir.

## Neler yapar?

- Fotoğrafları, RAW dosyalarını ve videoları boyutu, biçimi ve film simülasyonuyla birlikte gün gün gösterir
- **Favoriler:** Beğendiğiniz her fotoğrafa bir kalp. Kalpler klasörlerin küçük resimlerinde de görünür, hepsi tek sayfada toplanır
- **Albümler** her klasörden fotoğrafı bir ad altında toplar, örneğin paylaşmak istediklerinizi. Dosyalar yerinde kalır, hiçbir şey kopyalanmaz
- **Sabitlenmiş klasörler** kenar çubuğunun en üstünde durur
- **Aradaki çizgileri sürükleyerek** kenar çubuğunu ve bilgi panelini genişletip daraltabilirsiniz. Çift tıklama ilk genişliğe döndürür
- **Klasörler** fotoğrafların üstünde ya da oluşturuldukları günde, fotoğrafların arasında durur. **Folders on top** (klasörler üstte) düğmesiyle seçersiniz, uygulama bunu hatırlar. İçinde hiç fotoğraf ya da video olmayan klasörler burada görünmez, yalnızca kenar çubuğunda durur
- **Videolar** uygulamanın içinde oynar. Ses ayarı vardır ve son seviyeyi hatırlar
- Fotoğraf ve videoları 90 derece sağa ya da sola **döndürür**, dosyaları değiştirmez
- Taşır, kopyalar, yeniden adlandırır ve siler. JPEG ile RAW dosyası hep birlikte gider. Silinenler Geri Dönüşüm Kutusu'na düşer, Ctrl+Z taşımayı geri alır
- Fotoğrafları ada ya da film simülasyonuna göre bulur, bütün ayarlarını gösterir: dinamik aralık, gren, beyaz dengesi, ton eğrisi ve diğerleri
- Göz açıp kapayana kadar açılır. Rust ile yazılmış, yaklaşık 2 MB'lık tek bir dosyadır

## Kurulum

Windows 11 yüklü bir bilgisayar gerekir. Windows 10'da da (2004 ve sonrası) çalışması beklenir ama denenmedi.

1. **[Kurulumu indirin](../../releases/latest/download/GalleryPlusSetup.exe)**. GalleryPlusSetup adında tek bir dosyadır, yaklaşık 3,5 MB.
2. Dosyayı tarayıcınızın indirilenler listesinden ya da **İndirilenler** klasöründen açın.
3. **Install** (kur) düğmesine basın. Masaüstünde kısayol istemiyorsanız önce kutudaki işareti kaldırın.
   Önerilen klasör çoğu kişi için uygundur. Başka bir yere, örneğin başka bir diske kurmak isterseniz önce **Change** (değiştir) düğmesine basın.
4. **Open Gallery+** (Gallery+'ı aç) düğmesine basın.

<img src="docs/setup.png" width="49%" alt="Kurulumun ilk sayfası; kurulacak klasör, masaüstü kısayolu kutusu ve kurma düğmesi"> <img src="docs/setup-done.png" width="49%" alt="Son sayfa ve uygulamayı açma düğmesi">

Hepsi bu. Ayrıca indirmeniz ya da ayarlamanız gereken bir şey yok.

### Bütün fotoğrafları Gallery+ ile açmak

Dosya Gezgini'nde çift tıkladığınız fotoğraf Gallery+'da, büyük ve klasörünün geri kalanıyla birlikte açılabilir. Windows bu seçimi yalnızca size bırakır:

1. Gallery+'da bir fotoğrafa sağ tıklayıp **Always open photos with Gallery+** seçeneğine basın. Windows'un ayarları açılır.
   **Ayarlar > Uygulamalar > Varsayılan uygulamalar > Gallery+** yolunu da izleyebilirsiniz.
2. **.jpg** gibi bir dosya türüne tıklayıp **Gallery+**'ı seçin. .png ve .heic gibi kullandığınız diğer türler için de aynısını yapın.

Gallery+ zaten açıksa fotoğraf o pencerede açılır.

### Bilgisayarınız uyarı gösterirse

Gallery+ yeni bir uygulama ve ücretli bir imzası yok, bu yüzden tarayıcınız ya da Windows onu tanımadığını söyleyebilir.
Yalnızca bu sayfadan indirdiyseniz devam edin.

| Gördüğünüz | Yapmanız gereken |
| --- | --- |
| Edge, dosyanın genellikle indirilmediğini söylüyor | İndirilenler listesinde dosyanın üzerine gelip **…** düğmesine, ardından **Sakla**, **Daha fazla göster** ve **Yine de sakla**'ya basın |
| Mavi bir pencerede "Windows kişisel bilgisayarınızı korudu" yazıyor | **Ek bilgi**'ye, ardından **Yine de çalıştır**'a basın |
| Kurulumda "Windows doesn't allow installing in that folder" yazıyor | Program Files gibi bazı klasörler Windows'a aittir. Başka bir klasör seçin ya da **Reset** ile önerilene dönün |
| Windows, Akıllı Uygulama Denetimi'nin (Smart App Control) uygulamayı engellediğini söylüyor | Windows burada istisna tanımıyor, bu yüzden uygulama şimdilik bu bilgisayara kurulamaz |

### Daha sonra

- **Güncellemek için** uygulama yeni sürümü haber verdiğinde **Update** (güncelle) düğmesine basın. Uygulama bir an kapanır ve kendiliğinden yeniden açılır.
  Yeni sürüme yalnızca açılırken bakar. **Later** (sonra) derseniz kenar çubuğunda **New update** düğmesi bekler. 0.1.0 sürümü bunu henüz yapamaz;
  o sürümden geçmek için [kurulumu bir kez daha indirip](../../releases/latest/download/GalleryPlusSetup.exe) açın. Uygulamayı nereye kurduysanız orada bulur.
- **Favorileriniz ve albümleriniz kalır.** Uygulamadan ayrı bir yerde saklanırlar ve hiçbir güncelleme onlara dokunmaz.
- **Başka bir klasöre taşımak için** kurulumu açın, **Change** ile klasörü seçip **Move** (taşı) düğmesine basın.
- **Kaldırmak için** Windows'ta **Ayarlar > Uygulamalar > Yüklü uygulamalar** sayfasını açıp Gallery+'ı bulun. Fotoğraf ve videolarınız
  kalır. Silinmesi için kutuyu işaretlemediğiniz sürece favorileriniz ve albümleriniz de kalır.

## Favoriler

![Bütün favoriler tek sayfada](docs/favorites.png)

Fotoğrafın üzerindeki kalbe tıklayın ya da F'ye basın. Kenar çubuğundaki **Favorites**, nerede olurlarsa olsunlar hepsini gösterir. Her klasörün yanında içindeki favori sayısı yazar.

- JPEG ile RAW dosyası tek bir favoridir.
- Fotoğrafları ya da klasörleri uygulamada yeniden adlandırdığınızda veya taşıdığınızda kalpler de birlikte gider. Fotoğrafı başka bir program
  taşıdıysa, şimdi bulunduğu klasörü açtığınızda kalbi geri gelir.
- `%LOCALAPPDATA%\GalleryPlus\favorites.json` dosyasında saklanırlar. Uygulama son değişiklikten önceki hali de tutar; ayrıca değişiklik yaptığınız son on günün
  her birinden bir kopya, yanındaki `backup` klasöründe durur. Dosya bozulur ya da kaybolursa uygulama kendiliğinden son sağlam kopyayla devam eder.

## Albümler

![Bütün fotoğrafları seçili, başka bir programa sürüklenmeye hazır bir albüm](docs/album.png)

Albüm, yalnızca Gallery+'ta var olan bir klasördür. Hangi fotoğrafların bir arada durduğunu hatırlar, fotoğraflar nerede olursa olsun. Diskte yer kaplamaz.

1. Bir klasörde ya da favorilerinizde fotoğrafları seçip **Add to album** (albüme ekle) düğmesine basın. Bir albüm ya da **New album** (yeni albüm) seçin.
   A tuşuna da basabilir ya da fotoğrafları kenar çubuğundaki albümün üstüne sürükleyebilirsiniz.
2. Albümü kenar çubuğundan açın. Paylaşmak için **Select all** (hepsini seç) düğmesine basın ve fotoğrafları başka bir programa sürükleyin,
   örneğin tarayıcınızda yükleme yapacağınız sayfaya. Sürüklemek yerine Ctrl+C ile kopyalayabilirsiniz.

- Yalnızca gördüğünüz fotoğraflar gider, RAW dosyaları gitmez, çünkü çoğu site onları kabul etmez.
- Delete tuşu fotoğrafı albümden çıkarır, Ctrl+Z geri koyar. Dosyaya dokunulmaz.
- Albümlerin sırasını değiştirmek için albümü kenar çubuğunda yukarı ya da aşağı sürükleyin.
- Bir albümü yeniden adlandırmak ya da silmek için ona sağ tıklayın. Fotoğraflar yerinde kalır.
- Kalpler gibi albümler de yeniden adlandırdığınız ya da taşıdığınız fotoğrafları izler. Favorilerin yanındaki `albums` klasöründe, kendi yedekleriyle saklanırlar.

## Yakından bakın

![Büyük görünümde bir fotoğraf ve döndürme düğmeleri](docs/large.png)

- **Bakmak:** Fotoğrafı büyük açmak için çift tıklayın. Farenin gösterdiği yere yakınlaşmak ve uzaklaşmak için tekerleği çevirin
  ya da fotoğrafa çift tıklayın. Sürükleyerek çevreye bakın; yakınlaştırılmamışken sürüklemek bir sonrakine geçirir.
- **Döndürmek:** Yuvarlak okları kullanın ya da sağa döndürmek için R'ye, sola döndürmek için Shift+R'ye basın. Uygulama bunu hatırlar. Dosyanın kendisi
  değişmediği için fotoğraf diğer programlarda eskisi gibi görünür.
- **Tam ekran:** F11'e basın ya da dört köşeli düğmeyi kullanın. Fare durunca düğmeler kaybolur. Esc pencereye döner.
- **Slayt gösterisi:** S'ye basın. Her fotoğraf dört saniye kalır, videolar sonuna kadar oynar. Boşluk tuşu gördüğünüz fotoğrafta durur.
- **Ses:** Videonun altındaki çubuk sesi ayarlar, hoparlöre tıklamak sesi kapatıp açar.

![Ses ayarıyla birlikte bir video](docs/video.png)

### Tuşlar ve fare

| Tuş | Ne yapar |
| --- | --- |
| Ok tuşları | Fotoğraflar arasında gezer |
| Enter ya da çift tıklama | Büyük görünümü açar, kapatır |
| F | Kalp ekler, kaldırır |
| A | Albüme ekler |
| R, Shift+R | Sağa, sola döndürür |
| F11 | Tam ekrana geçer, geri döner |
| S | Slayt gösterisini başlatır, durdurur |
| +, -, 0 | Büyük görünümde yakınlaştırır, uzaklaştırır, fotoğrafın tamamını gösterir |
| Boşluk | Seçer, seçimi kaldırır. Büyük görünümde videoyu oynatır |
| Yukarı, Aşağı, M | Video açıkken sesi açar, kısar, kapatır |
| Ctrl+A, Ctrl+tıklama, Shift+tıklama | Görünenlerin hepsini, bir tane daha ya da bir aralığı seçer |
| Ctrl+C, Ctrl+X, Ctrl+V | Dosyaları kopyalar, keser, yapıştırır. Dosya Gezgini ile de çalışır |
| F2, Delete, Ctrl+Z | Yeniden adlandırır, siler, geri alır. Albümde Delete fotoğrafı yalnızca albümden çıkarır |
| Ctrl+F | Ada ya da film simülasyonuna göre arar |
| Ctrl+Shift+N | Yeni klasör |
| Alt+Sol, Alt+Sağ, Alt+Yukarı | Geri, ileri, bir üst klasör |
| Sağ tıklama | Fotoğraf ya da klasörle yapılabilecek her şey. Klasörler de buradan sabitlenir |
| Sürükleme | Fotoğrafları klasöre taşır, Ctrl ile kopyalar. Albümün üstüne bırakılanlar albüme eklenir. Başka programlara da sürüklenebilir |

## Bir şey çalışmazsa

| Gördüğünüz | Yapmanız gereken |
| --- | --- |
| "Windows can't play this video here" | Microsoft Store'dan *HEVC Video Uzantıları*'nı kurun. Windows bunu yeni kameraların videoları için ister |
| Bir HEIF ya da RAW fotoğrafın resmi yok | Microsoft Store'dan *HEIF Image Extensions* ya da *Raw Image Extension* uygulamasını kurun |
| Bir favori ya da albümdeki bir fotoğraf görünmüyor | Bağlı olmayan bir diskte olabilir. Disk bağlanınca geri gelir |

Uygulama sorunları `%LOCALAPPDATA%\GalleryPlus\log.txt` dosyasına yazar. Bunu bir bildirime eklemeden önce içine göz atın.

## Gizlilik

Hesap yok, reklam yok, izleme yok. Uygulama açılırken GitHub'a bir kez yeni sürüm olup olmadığını sorar ve yalnızca siz isterseniz indirir.
GitHub'a yalnızca kendi adını ve sürümünü söyler, sizin ya da fotoğraflarınız hakkında hiçbir şey göndermez. İnterneti başka hiçbir şey için kullanmaz, hatırladığı her şey bilgisayarınızdaki o tek klasörde kalır.

## Kendiniz derleyin

Güncel bir [Rust](https://rustup.rs) ve onun istediği C++ derleme araçları gerekir.

```powershell
cargo run --release -p gallery-plus
```

uygulamayı açar. Şu da kurulumu, yani `dist\GalleryPlusSetup.exe` dosyasını hazırlar:

```powershell
powershell -ExecutionPolicy Bypass -File build.ps1
```

`cargo test` testleri çalıştırır. Uygulama ve kurulum belleğe çizildiği için hiçbir pencere açılmaz.

Klasörlerin ne içerdiği ve kullanılan diğer çalışmalar [İngilizce sayfada](README.md#build-it-yourself) yazıyor.

## Lisans

[MIT](LICENSE). FUJIFILM ile kameralarının ve film simülasyonlarının adları FUJIFILM Corporation'ın ticari markalarıdır ve burada
yalnızca uygulamanın ne gösterdiğini anlatmak için geçer. Gallery+, Fujifilm tarafından yapılmadı, onaylanmadı ve desteklenmiyor.
