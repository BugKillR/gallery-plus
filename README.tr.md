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
- **Sabitlenmiş klasörler** kenar çubuğunun en üstünde durur
- **Videolar** uygulamanın içinde oynar. Ses ayarı vardır ve son seviyeyi hatırlar
- Fotoğraf ve videoları 90 derece sağa ya da sola **döndürür**, dosyaları değiştirmez
- Taşır, kopyalar, yeniden adlandırır ve siler. JPEG ile RAW dosyası hep birlikte gider. Silinenler Geri Dönüşüm Kutusu'na düşer, Ctrl+Z taşımayı geri alır
- Fotoğrafları ada ya da film simülasyonuna göre bulur, bütün ayarlarını gösterir: dinamik aralık, gren, beyaz dengesi, ton eğrisi ve diğerleri
- Göz açıp kapayana kadar açılır. Rust ile yazılmış, 2 MB'tan küçük tek bir dosyadır

## Kurulum

Windows 11 yüklü bir bilgisayar gerekir. Windows 10'da da (2004 ve sonrası) çalışması beklenir ama denenmedi.

1. **[Kurulumu indirin](../../releases/latest/download/GalleryPlusSetup.exe)**. GalleryPlusSetup adında tek bir dosyadır, yaklaşık 3 MB.
2. Dosyayı tarayıcınızın indirilenler listesinden ya da **İndirilenler** klasöründen açın.
3. **Install** (kur) düğmesine basın. Masaüstünde kısayol istemiyorsanız önce kutudaki işareti kaldırın.
   Önerilen klasör çoğu kişi için uygundur. Başka bir yere, örneğin başka bir diske kurmak isterseniz önce **Change** (değiştir) düğmesine basın.
4. **Open Gallery+** (Gallery+'ı aç) düğmesine basın.

<img src="docs/setup.png" width="49%" alt="Kurulumun ilk sayfası; kurulacak klasör, masaüstü kısayolu kutusu ve kurma düğmesi"> <img src="docs/setup-done.png" width="49%" alt="Son sayfa ve uygulamayı açma düğmesi">

Hepsi bu. Ayrıca indirmeniz ya da ayarlamanız gereken bir şey yok.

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

- **Güncellemek için** [kurulumu yeniden indirip](../../releases/latest/download/GalleryPlusSetup.exe) açın. Uygulamayı nereye kurduysanız orada bulur.
- **Favorileriniz kalır.** Uygulamadan ayrı bir yerde saklanırlar ve hiçbir güncelleme onlara dokunmaz.
- **Başka bir klasöre taşımak için** kurulumu açın, **Change** ile klasörü seçip **Move** (taşı) düğmesine basın.
- **Kaldırmak için** Windows'ta **Ayarlar > Uygulamalar > Yüklü uygulamalar** sayfasını açıp Gallery+'ı bulun. Fotoğraf ve videolarınız
  kalır. Silinmesi için kutuyu işaretlemediğiniz sürece favorileriniz de kalır.

## Favoriler

![Bütün favoriler tek sayfada](docs/favorites.png)

Fotoğrafın üzerindeki kalbe tıklayın ya da F'ye basın. Kenar çubuğundaki **Favorites**, nerede olurlarsa olsunlar hepsini gösterir. Her klasörün yanında içindeki favori sayısı yazar.

- JPEG ile RAW dosyası tek bir favoridir.
- Fotoğrafları ya da klasörleri uygulamada yeniden adlandırdığınızda veya taşıdığınızda kalpler de birlikte gider. Fotoğrafı başka bir program
  taşıdıysa, şimdi bulunduğu klasörü açtığınızda kalbi geri gelir.
- `%LOCALAPPDATA%\GalleryPlus\favorites.json` dosyasında saklanırlar. Uygulama son değişiklikten önceki hali de tutar; ayrıca değişiklik yaptığınız son on günün
  her birinden bir kopya, yanındaki `backup` klasöründe durur. Dosya bozulur ya da kaybolursa uygulama kendiliğinden son sağlam kopyayla devam eder.

## Yakından bakın

![Büyük görünümde bir fotoğraf ve döndürme düğmeleri](docs/large.png)

- **Bakmak:** Fotoğrafı büyük açmak için çift tıklayın. Farenin gösterdiği yere yakınlaşmak ve uzaklaşmak için tekerleği çevirin
  ya da fotoğrafa çift tıklayın. Sürükleyerek çevreye bakın; yakınlaştırılmamışken sürüklemek bir sonrakine geçirir.
- **Döndürmek:** Yuvarlak okları kullanın ya da sağa döndürmek için R'ye, sola döndürmek için Shift+R'ye basın. Uygulama bunu hatırlar. Dosyanın kendisi
  değişmediği için fotoğraf diğer programlarda eskisi gibi görünür.
- **Ses:** Videonun altındaki çubuk sesi ayarlar, hoparlöre tıklamak sesi kapatıp açar.

![Ses ayarıyla birlikte bir video](docs/video.png)

### Tuşlar ve fare

| Tuş | Ne yapar |
| --- | --- |
| Ok tuşları | Fotoğraflar arasında gezer |
| Enter ya da çift tıklama | Büyük görünümü açar, kapatır |
| F | Kalp ekler, kaldırır |
| R, Shift+R | Sağa, sola döndürür |
| Boşluk | Seçer, seçimi kaldırır. Büyük görünümde videoyu oynatır |
| Yukarı, Aşağı, M | Video açıkken sesi açar, kısar, kapatır |
| Ctrl+A, Ctrl+tıklama, Shift+tıklama | Görünenlerin hepsini, bir tane daha ya da bir aralığı seçer |
| Ctrl+C, Ctrl+X, Ctrl+V | Dosyaları kopyalar, keser, yapıştırır. Dosya Gezgini ile de çalışır |
| F2, Delete, Ctrl+Z | Yeniden adlandırır, siler, geri alır |
| Ctrl+F | Ada ya da film simülasyonuna göre arar |
| Ctrl+Shift+N | Yeni klasör |
| Alt+Sol, Alt+Sağ, Alt+Yukarı | Geri, ileri, bir üst klasör |
| Sağ tıklama | Fotoğraf ya da klasörle yapılabilecek her şey. Klasörler de buradan sabitlenir |
| Sürükleme | Fotoğrafları klasöre taşır, Ctrl ile kopyalar. Başka programlara da sürüklenebilir |

## Bir şey çalışmazsa

| Gördüğünüz | Yapmanız gereken |
| --- | --- |
| "Windows can't play this video here" | Microsoft Store'dan *HEVC Video Uzantıları*'nı kurun. Windows bunu yeni kameraların videoları için ister |
| Bir HEIF ya da RAW fotoğrafın resmi yok | Microsoft Store'dan *HEIF Image Extensions* ya da *Raw Image Extension* uygulamasını kurun |
| Bir favori görünmüyor | Bağlı olmayan bir diskte olabilir. Disk bağlanınca geri gelir |

Uygulama sorunları `%LOCALAPPDATA%\GalleryPlus\log.txt` dosyasına yazar. Bunu bir bildirime eklemeden önce içine göz atın.

## Gizlilik

Hesap yok, reklam yok, izleme yok. Uygulama interneti hiç kullanmaz, hatırladığı her şey bilgisayarınızdaki o tek klasörde kalır.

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
