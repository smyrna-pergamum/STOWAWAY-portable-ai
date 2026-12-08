# Stowaway Builder — Tasarım Belgesi (v0.3)

> **v0.3 değişikliği:** İki kullanım modu var: **Agent mode** (ana ve varsayılan) ve **Chat mode**.
> Agent mode arka planda **OpenCode** kodlama ajanını kullanır, ama arayüzde OpenCode adı geçmez;
> yalnız "Agent mode" / "Chat mode" yazar. Ayrıntılar §11'de. §1'deki ekran çizimi v0.2'den kaldı;
> güncel ekran `ui/index.html`.
>
> **Hedef sistem tek seçimlidir:** her USB tek bir hedef (işletim sistemi + mimari) için hazırlanır.
> Birden çok hedef seçmek, yanlış başlatıcı/runtime eşleşmesine ve hatalara yol açacağı için kaldırıldı.

> **Amaç:** Hugging Face'ten ya da bilgisayardan seçilen bir GGUF modelini, gerekli çalıştırma
> dosyalarıyla birlikte USB'ye hazırlamak. Kullanıcı USB'yi hedef bilgisayara takar, başlatıcıya
> tıklar ve modeli tarayıcıda kullanır. İnternet, Python ya da Ollama gerekmez.
>
> **Program dili: İngilizce.** Bu belge Türkçe; arayüzdeki tüm metinler İngilizce yazılır
> (bkz. §1 ve `ui/index.html`).
>
> v0.1'den farkı: senin şartnamen ve arayüz taslağın temel alındı; benim önerdiğim teknik
> ayrıntılar (llama.cpp sürüm çözümleme, HF API, exFAT notları) bunun içine yerleştirildi.

---

## 1. Ana ekran

Senin taslağındaki düzen korunur: solda numaralı üç adım, sağda **On the USB** özeti, altta durum
çubuğu ve ana düğme. Benim taslağımdan gelenler: mimari seçimi, sohbet geçmişi seçeneği, biçimlendirme uyarısı.

```
┌ Stowaway Builder v0.1 ───────────────────────────────────────────────────────┐
│ Your AI, wherever you go.                         (✓ Ready for offline use) │
│ Pick a model, prepare your USB, run it anywhere.                           │
├──────────────────────────────────────────────┬─────────────────────────────┤
│ 01 TARGET DRIVE                              │ ON THE USB                  │
│ [ SanDisk Ultra USB 3.0 · E: · 64 GB ▾ ]     │   [ AI USB ]                │
│ ███░░░░░░░░░░░░░░  6.4 GB / 64 GB            │   start-windows.bat         │
│ 02 MODEL                                     │   start-linux.sh            │
│ [ Hugging Face | From computer ]             │   Prelude 9B · Q4_K_M       │
│ Model link [huggingface.co/…/prelude-base ]  │   llama.cpp · Windows x64   │
│ Prelude 9B  GGUF  [Q4_K_M · 5.8 GB ▾]        │   llama.cpp · Linux x64     │
│ ⚠ Base model: continues text instead of chat │ Model              5.8 GB   │
│ 03 RUN SETTINGS                              │ Runtime files      0.6 GB   │
│ Target system [Windows · x64 ▾]              │ Total approx.      6.4 GB   │
│ Acceleration [Auto ▾]   Interface [Standard▾]│ ⓘ Prepare once. Use offline.│
│ Chat history [Save on USB ▾] File sys [exFAT]│                             │
│ [ ] Format USB   Off: existing files kept    │                             │
├──────────────────────────────────────────────┴─────────────────────────────┤
│ ● Ready to prepare                    [Advanced settings] [Prepare USB →]  │
└────────────────────────────────────────────────────────────────────────────┘
```

| Alan | Seçenekler (arayüzdeki İngilizce ad) |
|---|---|
| **Target drive** | Sürücü adı, harf, kapasite, boş alan; gereken alan çubuğu |
| **Model source** | `Hugging Face` / `From computer` |
| **Model** | Depo bağlantısı / arama, ya da yerel `.gguf` dosyası |
| **Model file** | Boyutlarıyla GGUF sürümleri (quant) |
| **Target system** | `Windows · x64`, `Windows · ARM64`, `Linux · x64`, `Linux · ARM64`, `macOS · Apple Silicon`, `macOS · Intel` — **tek seçim** |
| **Acceleration** | `Auto` / `CPU only` / `GPU (Vulkan, CUDA, Metal)` |
| **Interface** | `Standard chat` / `Open WebUI (advanced)` — ikincisi sonraki sürüm |
| **Chat history** | `Save on USB` / `Temporary session` |
| **File system** | `exFAT` (önerilen) |
| **Format USB** | Kapalı: mevcut dosyalar korunur, `Stowaway/` klasörü eklenir. Açık: exFAT ile silinir |
| **Alt çubuk** | Durum, `Advanced settings`, `Prepare USB` |

Varsayılan işlem **biçimlendirmeden** `Stowaway/` klasörü eklemektir. Biçimlendirme ayrıca seçilir;
son onay penceresi sürücü adını, harfini ve kapasitesini gösterir ve kullanıcının sürücü harfini
yazmasını ister.

**Advanced settings** penceresi: bağlam uzunluğu, port, GPU katman sayısı, küme boyutu, birim
etiketi, HF erişim anahtarı, llama.cpp sürümünü sabitleme, önbellek klasörü.

## 2. Model seçimi

### 2.1 Hugging Face

| İş | Uç nokta |
|---|---|
| Arama | `GET https://huggingface.co/api/models?search={q}&filter=gguf&sort=downloads&limit=30` |
| Model bilgisi, lisans, gated | `GET https://huggingface.co/api/models/{repo}` → `cardData.license`, `gated`, `sha` (commit) |
| Dosyalar (boyut, SHA-256) | `GET https://huggingface.co/api/models/{repo}/tree/{sha}?recursive=true` → `.gguf`, `lfs.oid` |
| İndirme | `GET https://huggingface.co/{repo}/resolve/{sha}/{file}` (`Range` ile devam) |

- Bağlantı yapıştırılabilir (`huggingface.co/org/repo`, `…/blob/main/x.gguf`) ya da arama yapılır.
- Yalnız GGUF dosyaları listelenir: boyut, quant türü, lisans.
- **Bölünmüş GGUF** (`-00001-of-0000N.gguf`): tüm parçalar birlikte seçilir; llama-server'a ilk parça verilir.
- **Görsel modeller**: `mmproj-*.gguf` önerilir ve birlikte paketlenir.
- **Base / Instruct**: depo adı, etiketler (`base`, `instruct`, `chat`) ve GGUF'taki
  `tokenizer.chat_template` alanına bakılır. Sohbet şablonu yoksa uyarı:
  *"Base model: continues text instead of chatting."*
- İndirme duraklatılabilir; bağlantı kesilince kaldığı yerden sürer.
- İndirme depo **commit'ine** sabitlenir (`sha`), paket kaydına yazılır → tekrarlanabilir.
- Özel/kilitli depolar için erişim anahtarı Windows Credential Manager'da saklanır; USB'ye kopyalanmaz.

### 2.2 Bilgisayardan

- `.gguf` seçilir; ilk 4 bayt `GGUF` olmalı.
- Başlıktan okunur: mimari, parametre sayısı, quant, bağlam uzunluğu, sohbet şablonu.
- Bölünmüş modelde eksik parçalar listelenir.
- Görsel modellerde `mmproj` dosyası ayrıca istenir.

## 3. Hazırlama akışı

1. USB ve hedef sistemler seçilir.
2. Model + çalıştırma paketleri için gereken alan hesaplanır (exFAT kümesi payıyla).
3. Gerekiyorsa onayla biçimlendirilir (ayrı yetkili yardımcı, §8).
4. Seçilen hedef için uygun llama.cpp paketi indirilir (önbellekten, varsa).
5. Model indirilir (doğrudan USB'ye, `.part` olarak) ya da yerelden kopyalanır.
6. SHA-256 doğrulaması: HF `lfs.oid`, GitHub varlığındaki `digest`.
7. Başlatıcılar, `config/package.json`, `KULLANIM.txt`, `licenses/` yazılır.
8. Paket bütünlüğü kontrolü (her dosya kayıttaki özetle karşılaştırılır).
9. Sonuç ekranı: `Open folder` · `Test on this PC` · `Safely eject`.

Durumlar ayrı gösterilir:
- **Verified** — dosyalar doğrulandı.
- **Tested** — bu bilgisayarda gerçekten çalıştırıldı (yalnız hazırlayıcı ile aynı sistem için).

Yarım kalan paket asla "ready" gösterilmez: `package.json` en son, tüm doğrulamalar geçince
yazılır; yoksa başlatıcı "incomplete package" der.

## 4. USB klasör yapısı

```text
Stowaway/
├── start-windows.bat
├── start-linux.sh
├── start-macos.command
├── launcher/
│   ├── stowaway-launcher-windows-x64.exe
│   ├── stowaway-launcher-linux-x64
│   └── stowaway-launcher-macos-arm64
├── runtime/
│   ├── windows-x64/{cpu,vulkan,cuda}/
│   ├── linux-x64/{cpu,vulkan}/
│   └── macos-arm64/
├── models/
│   └── prelude-9b-Q4_K_M.gguf
├── config/
│   └── package.json
├── data/
│   ├── chats/          (Save on USB seçiliyse tarayıcı profili burada)
│   └── cache/
├── logs/
├── licenses/           (llama.cpp MIT, model lisansı, Open WebUI)
└── KULLANIM.txt        (programın dili İngilizce olduğu için: README.txt)
```

Yalnız seçilen hedefin dosyaları eklenir. USB'de tek bir hedef ve onun tek başlatıcısı bulunur;
aşağıdaki ağaç olası klasörlerin hepsini gösterir.
Biçimlendirme kapalıyken her şey `Stowaway/` altına gider; açıkken kök dizine de konabilir
(`Advanced settings`).

`config/package.json`:

```json
{
  "schema": 1,
  "created": "2026-12-08T10:00:00Z",
  "builder": "0.1.0",
  "llamacpp": "b6xxx",
  "target": "windows-x64",
  "acceleration": "auto",
  "interface": "standard",
  "chatHistory": "usb",
  "server": { "host": "127.0.0.1", "port": 18080, "ctx": 8192, "ngl": "auto" },
  "models": [{
    "file": "models/prelude-9b-Q4_K_M.gguf",
    "source": "hf", "repo": "openeurollm/prelude-base", "revision": "<commit sha>",
    "sha256": "…", "license": "…", "kind": "base", "default": true
  }],
  "files": { "runtime/windows-x64/cpu/llama-server.exe": "sha256:…" }
}
```

## 5. Başlatıcı

İş mantığı betiklerde değil, **küçük bir Rust programında** (`stowaway-launcher`) durur. Betikler
yalnızca doğru başlatıcıyı çağıran ince kabuklardır:

```bat
@echo off
setlocal
cd /d "%~dp0"
"launcher\stowaway-launcher-windows-x64.exe" %*
if errorlevel 1 pause
```

```sh
#!/bin/sh
cd "$(dirname "$0")" || exit 1
case "$(uname -m)" in x86_64|amd64) A=x64 ;; aarch64|arm64) A=arm64 ;; *) echo "Unsupported CPU: $(uname -m)"; exit 1 ;; esac
exec "./launcher/stowaway-launcher-linux-$A" "$@"
```

(`start-windows.bat` CRLF; `.sh` / `.command` LF, BOM'suz UTF-8. Windows betiği ARM64 cihazda
`PROCESSOR_ARCHITECTURE`'a bakıp `-arm64` başlatıcıyı seçer.)

Başlatıcının yaptıkları:
1. Kendi konumundan USB kökünü bulur (sürücü harfine bağlı değil; boşluk ve Türkçe karakterli yollar desteklenir).
2. `config/package.json` okur; eksik/yarım paketse açık mesajla durur.
3. İşletim sistemi, mimari, boş RAM, GPU kontrolü. Model + bağlam RAM'e sığmıyorsa:
   *"This model needs about 7.2 GB of memory; this computer has 5.9 GB free."*
4. Arka uç seçimi: CUDA (`nvidia-smi` var) → Vulkan → CPU. GPU başlatılamazsa
   *"GPU failed to start. Continue on CPU?"*
5. Linux/macOS: exFAT'ta çalıştırma izni yoksa ya da `noexec` bağlıysa, **kullanıcı onayıyla**
   runtime'ı `~/.cache/stowaway/` altına kopyalar. macOS'ta karantina özniteliğini temizler;
   imzasız ikili engellenirse ne yapılacağını anlatır.
6. Port: tercih edilen sabit port (`18080`), doluysa sıradaki. (Sohbet geçmişi tarayıcıda
   köken = host+port olarak tutulduğu için mümkün olduğunca aynı port.)
7. `llama-server -m … --host 127.0.0.1 --port … -c … -ngl …` başlatır, `/health` hazır olana kadar bekler.
8. Tarayıcıyı açar (bkz. §6 sohbet geçmişi).
9. Küçük bir konsol/tepsi penceresi: `Stop and exit` → **yalnız kendi başlattığı** süreçleri
   (PID ile, Windows'ta Job Object) kapatır. Başlatıcı ölürse sunucu da ölür.
10. Günlükler `logs/`'a.

İlk hazırlamadan sonra temel kullanım **internetsizdir**.

## 6. Sohbet arayüzü ve geçmiş

**Standard chat (v0.1):** llama-server'ın yerleşik web arayüzü. Ek indirme yok.

Yerleşik arayüz sohbetleri **tarayıcının** depolamasında tutar (sunucuda değil). Bu yüzden:

- **Save on USB:** Başlatıcı, tarayıcıyı USB'deki bir profille açar:
  Edge/Chrome/Chromium → `--user-data-dir=<USB>/Stowaway/data/chats/browser --app=http://127.0.0.1:18080`;
  Firefox → `-profile <USB>/…`. Windows'ta Edge her zaman var. Uygun tarayıcı yoksa varsayılan
  tarayıcı açılır ve "history will not be saved on the USB" uyarısı verilir.
- **Temporary session:** Geçici profil klasörü, kapanışta silinir.
- "Bilgisayarda hiç iz bırakmaz" sözü **verilmez** (işletim sistemi önbellekleri, takas dosyası vb.).

**Open WebUI (sonraki sürüm):** Python 3.11 + bağımlılıklar, hedef başına `uv` ile USB'de
(`UV_PYTHON_INSTALL_DIR`, `UV_LINK_MODE=copy` — exFAT'ta symlink yok), `DATA_DIR` USB'de,
`OPENAI_API_BASE_URL=http://127.0.0.1:<port>/v1`. Hedef başına ~1.5–2 GB. Her hedefte çevrimdışı
çalıştığı test edilmeden "kurulumsuz taşınabilir" diye sunulmaz. Lisansı marka korumasını şart
koşar; değiştirilmeden paketlenir.

## 7. llama.cpp paketleri ve platform desteği

Kaynak: `GET https://api.github.com/repos/ggml-org/llama.cpp/releases?per_page=10` → program dosyası içeren **en yeni `bNNNNN` derlemesi** (ya da sabitlenen etiket).
**`/releases/latest` kullanılmaz:** test sırasında (2026-12-08) "latest" `v1.1.1` idi ve içinde yalnız `nightly-tag.txt` vardı; derlemeler ön sürüm (pre-release) olarak yayımlanıyor (§12).
macOS ve Linux paketleri artık `.zip` değil **`.tar.gz`**.
Varlık adları değişebildiği için **güncellenebilir desen tablosu** (`targets.json`) kullanılır:

| Hedef | Arka uç | Desen | USB klasörü |
|---|---|---|---|
| Windows x64 | CPU | `bin-win-cpu-x64\.zip$` | `runtime/windows-x64/cpu` |
| Windows x64 | Vulkan | `bin-win-vulkan-x64\.zip$` | `runtime/windows-x64/vulkan` |
| Windows x64 | CUDA 12 | `bin-win-cuda-12.*-x64\.zip$` + `cudart-.*win-cuda-12.*\.zip$` | `runtime/windows-x64/cuda` |
| Windows ARM64 | CPU | `bin-win-cpu-arm64\.zip$` | `runtime/windows-arm64/cpu` |
| Linux x64 | CPU | `bin-ubuntu-x64\.zip$` | `runtime/linux-x64/cpu` |
| Linux x64 | Vulkan | `bin-ubuntu-vulkan-x64\.zip$` | `runtime/linux-x64/vulkan` |
| Linux ARM64 | CPU | `bin-ubuntu-arm64\.zip$` *(yayımlanmıyorsa kendi CI derlememiz)* | `runtime/linux-arm64/cpu` |
| macOS Apple Silicon | Metal | `bin-macos-arm64\.zip$` | `runtime/macos-arm64` |
| macOS Intel | CPU | `bin-macos-x64\.zip$` | `runtime/macos-x64` |

**Acceleration** seçimine göre: `CPU only` → yalnız CPU paketi; `Auto` → CPU + mevcut GPU
paketleri (başlatıcı seçer); `GPU` → yalnız GPU paketleri (CPU yedeği yine de konur, küçük).

exFAT neden: 4 GB üstü dosya + Windows/macOS/Linux'ta okuma-yazma. Ama dosya sistemi tek
başına çalışmayı garanti etmez:
- Windows: CUDA için `cudart` DLL'leri paketle gelir; Vulkan için sürücü hedefte olmalı.
- Linux: llama.cpp Ubuntu derlemeleri glibc'ye bağlı; çok eski dağıtımlarda çalışmayabilir.
  Başlatıcı `ldd`/çalıştırma hatasını yakalayıp açıklar. `noexec` → yerel kopya (onaylı).
- macOS: imzasız ikili ve karantina; Apple Silicon ↔ Intel ayrımı.
- GPU desteği hedefteki sürücüye bağlıdır.

USB okuma hızı model açılışını yavaşlatabilir (ör. 5.8 GB, 100 MB/s USB'de ~1 dk).
`Advanced settings` → *"Copy model to local cache for faster start"* (isteğe bağlı).

## 8. Teknik yapı

**Rust çekirdek + Tauri 2 arayüzü** (NAVARCH/SPINNAKER ile aynı yığın). Arayüz prototipi:
`ui/index.html` — Tauri'nin ön yüzü olarak doğrudan kullanılacak.

| Bileşen | Görev |
|---|---|
| `usb` | Çıkarılabilir sürücüleri listeleme (WMI), kapasite, hedef doğrulama; sistem diski asla listelenmez |
| `model` | HF API, GGUF başlık okuma, quant/base/instruct tespiti |
| `download` | Devam ettirme, önbellek (`%LOCALAPPDATA%\Stowaway\cache`), SHA-256 |
| `runtime` | Hedefe uygun llama.cpp paketini çözme (`targets.json`) |
| `packager` | Model, runtime, başlatıcı, `package.json` yerleşimi; atomik güncelleme |
| `elevated-helper` | Yalnız biçimlendirme; ayrı yönetici süreci |
| `stowaway-launcher` | Taşınabilir başlatıcı (§5), ayrı crate, 6 hedef için derlenir |

- **Biçimlendirme** yalnız gerektiğinde UAC ile ayrı yardımcıda: disk numarası, seri no ve
  boyutu işlem anında yeniden doğrulanır (arada USB değiştiyse durur). İndirme ve kopyalama
  normal kullanıcı yetkisiyle yürür.

```powershell
Clear-Disk -Number $n -RemoveData -RemoveOEM -Confirm:$false
Initialize-Disk -Number $n -PartitionStyle MBR
New-Partition -DiskNumber $n -UseMaximumSize -AssignDriveLetter |
  Format-Volume -FileSystem exFAT -NewFileSystemLabel "STOWAWAY" -AllocationUnitSize 1048576 -Confirm:$false
```

- **Başlatıcı derlemesi:** Windows/Linux hedefleri Windows'tan çapraz derlenebilir; macOS
  ikilileri Apple SDK gerektirdiği için GitHub Actions (macOS runner) ile derlenip hazırlayıcının
  içine gömülür. Tüm hedefler tek CI iş akışında.
- **Güncelleme / onarım:** yeni dosyalar `.new` olarak yazılır, doğrulanır, sonra yer değiştirir;
  `package.json` en son güncellenir. Çalışan paketin üzerine doğrudan yazılmaz.

## 9. Sürüm kapsamı

Şartnamendeki "ilk sürüm" listesine eklediğin maddeleri (Linux dosyaları, ARM/x86, üç hedef
sistem) v0.1'e aldım. Listenin sonundaki **Linux ve macOS paketleri, çoklu model, onarma/güncelleme**
maddelerini, "Sonraki sürümler" başlığına ait olduklarını varsayarak aşağıya koydum —
Linux/macOS paketleri zaten v0.1'de olduğu için orada yalnız *tam test/iyileştirme* kalıyor.

**v0.1**
- Windows x64 hazırlama uygulaması, arayüz İngilizce.
- Hedefler: Windows x64/ARM64, Linux x64/ARM64, macOS Apple Silicon/Intel; USB başına **tek hedef**.
- Yerel GGUF + Hugging Face; devam eden indirme ve SHA-256 doğrulama.
- CPU ile çalıştırma; Acceleration seçeneği arayüzde, GPU paketleri v0.2.
- **Agent mode (varsayılan):** OpenCode + izin ayarları + başlangıçta klasör seçimi (§11).
- **Chat mode:** llama.cpp yerleşik sohbet arayüzü; sohbet geçmişi USB'de ya da geçici.
- `start-windows.bat`, `start-linux.sh`, `start-macos.command` + `stowaway-launcher`.
- Dosyaları koruyarak hazırlama; isteğe bağlı exFAT biçimlendirme.

**Sonraki sürümler**
- v0.2: Vulkan, NVIDIA CUDA, Metal hızlandırma.
- v0.3: Linux ve macOS paketlerinin gerçek donanımda test edilip "Tested" durumuna geçmesi.
- v0.4: Çoklu model (başlatıcıda model seçme ekranı).
- v0.5: Var olan USB paketini tanıma, onarma ve güncelleme.
- v0.6: Open WebUI gelişmiş paket.
- v1.0: İmzalı sürüm, GitHub yayını.

## 10. Tamamlanma ölçütleri (v0.1)

- Hazırlanan USB farklı sürücü harfiyle açılır ve çalışır.
- Hedef bilgisayarda Ollama ya da Python kurulumu gerekmez.
- Model internet kapalıyken çalışır.
- Boşluk ve Türkçe karakter içeren yollar çalışır (`E:\Yapay Zekâ\Stowaway\`).
- Kesilen indirme devam eder; yarım paket "ready" gösterilmez.
- Yanlış sürücünün biçimlendirilmesini önleyen hedef kontrolü vardır.
- Bellek yetersizliği anlaşılır mesajla açıklanır.
- Başlatıcı kapatıldığında başlattığı sunucu durur.
- Arayüzdeki tüm metinler İngilizcedir.

## 11. Agent mode (OpenCode)

### 11.1 Arayüz (v0.3 ekranı)

Sol taraf: **01 Target drive · 02 Usage mode · 03 Model · 04 Package settings**.
Sağ taraf: **Agent package** (dosya listesi + boyutlar) ve **Agent permissions**.

| Alan | İçerik |
|---|---|
| Usage mode | `Agent mode` — *Review and edit files, carry out tasks* (varsayılan) · `Chat mode` — *Talk with the model* |
| Mod notu | Agent: *You pick the work folder when you start the USB.* |
| Model ipucu | *For agent mode, pick a model that follows instructions and supports tool use.* |
| Model kartı | `GGUF` + `Tool use` / `No tool use` rozeti |
| Start screen | Agent → `Stowaway app · Agent` (varsayılan) / `Terminal · Agent`; Chat → `Stowaway app · Chat` (varsayılan) / `Web browser · Chat` |
| File changes | `Ask first` (varsayılan) / `Allow` / `Don't allow` |
| Run commands | `Ask first` (varsayılan) / `Allow` / `Don't allow` |
| Web access | `Ask first` (varsayılan) / `Allow` / `Don't allow` — ajanın web'den sayfa okuması |
| Session logs | `Save on USB` / `Temporary session` (Chat mode'da adı `Chat history`) |
| Bilgi kutusu | *Plug in. Pick a folder. Give it a task.* |

`Prepare USB` şu durumlarda **etkin değildir** (gri) ve durum çubuğu nedenini söyler:
- model seçilmemiş → *Pick a model to continue* (turuncu nokta),
- Agent mode'da araç kullanımı olmayan model → *This model can't run in agent mode*,
- hedef sistem yok ya da yer yetmiyor.

### 11.2 Araç kullanımı tespiti

Model, GGUF'taki `tokenizer.chat_template` alanında araç desteği (`tools`, `tool_call`) varsa
**Tool use** sayılır. Şablon yoksa (base model) Agent mode'a izin verilmez; Chat mode önerilir.
HF tarafında ön eleme için etiketler (`instruct`, `tool-use`, `function-calling`) ve dosya
listesindeki şablon da kullanılır; kesin karar GGUF başlığından (indirmenin ilk birkaç MB'ı, HTTP Range).
llama-server ajan için **`--jinja`** ile başlatılır (araç çağrıları için gerekli).

### 11.3 USB'deki ek dosyalar

```text
Stowaway/
├── agent/
│   ├── windows-x64/opencode.exe
│   ├── linux-x64/opencode
│   └── macos-arm64/opencode
├── config/
│   └── agent.json          (OpenCode yapılandırması, hazırlayıcı üretir)
└── data/
    └── agent/              (oturum veritabanı: OPENCODE_DB buraya)
```

Lisans: OpenCode MIT; `licenses/` altına konur.

### 11.4 Yapılandırma

OpenCode belgeleri (okundu: 2026-12-08, sürüm v2.4.6) **V2 yapılandırmasını** anlatıyor:
`providers`, `package`, `settings.baseURL`, `permissions` dizisi. Hazırlayıcının ürettiği dosya:

```json
{
  "model": "local/model",
  "update": "disable",
  "providers": {
    "local": {
      "name": "Local model",
      "package": "@opencode/ai/providers/openai-compatible",
      "settings": { "baseURL": "http://127.0.0.1:{PORT}/v1" },
      "models": { "model": { "name": "{MODEL_NAME}" } }
    }
  },
  "permissions": [
    { "action": "*",     "resource": "*", "effect": "allow" },
    { "action": "edit",  "resource": "*", "effect": "ask" },
    { "action": "shell", "resource": "*", "effect": "ask" }
  ]
}
```

- `File changes` → `edit` kuralı, `Run commands` → `shell` kuralı; değerler `ask` / `allow` / `deny`.
  Son eşleşen kural kazanır.
- `{PORT}` başlatıcı tarafından çalışma anında yazılır (boş port seçildiği için).
- Yapılandırma, çalışma klasörüne `opencode.json` olarak **yazılmaz** (kullanıcının projesini
  kirletmemek için). Başlatıcının bunu nasıl göstereceği (env değişkeni ya da genel config dizini)
  belgelerde netleşmedi → doğrulanacak.

### 11.5 Başlatma akışı (Agent mode)

1. Kullanıcı USB'deki **Stowaway** programını açar (§11.7). Program llama-server'ı `--jinja` ile
   başlatır, `/health` bekler.
2. Programın kendi **"Pick a work folder"** ekranı: sistem klasör seçici + son kullanılan klasörler.
   Hazırlık durumu gösterilir: *Model loaded · Agent ready · Git found*.
3. Hedefte gerekli araçları kontrol eder (`git` vb.); eksikse uyarır, durdurmaz.
4. OpenCode'u arka planda, seçilen klasör için başlatır
   (`OPENCODE_DB=<USB>/Stowaway/data/agent/opencode.db`, Temporary session'da geçici yol).
   Terminal görünmez; her şey program penceresinde olur.
5. `Stop and exit` ya da pencere kapanınca OpenCode ve llama-server birlikte kapanır.

`Terminal · Agent` seçildiyse eski yol kullanılır: OpenCode'un kendi terminal arayüzü açılır.

### 11.6 Doğrulanması gerekenler (riskler)

Belgelerde net olmayan ve **v0.1 kodlamasından önce denenmesi gereken** noktalar:

1. **Çevrimdışı çalışma:** `openai-compatible` sağlayıcı paketinin OpenCode ile birlikte geliyor mu,
   yoksa ilk çalıştırmada internetten mi indiriliyor? İndiriliyorsa hazırlayıcı bu paketi
   önbelleğe alıp USB'ye koymalı.
2. **Başlangıçta ağ isteği:** model kataloğu, LSP indirmeleri, paylaşım/telemetri — internetsiz
   açılışı engelliyor mu? Belgelenmiş kapatma ayarı yalnız `"update": "disable"`.
3. **Yapılandırma yolu:** özel config dosyası için belgelenmiş env değişkeni yok; alternatif:
   başlatıcı geçici bir `HOME`/config dizini ayarlar.
4. **Sunucu API'si:** OpenCode'un HTTP API'si belgelerde *deneysel* olarak geçiyor; izin yanıtı
   uç noktaları tam okunamadı. §11.7'deki programın ana yolu bu API'dir; API değişirse ya da
   yetersiz kalırsa yedek yol: program penceresinin içine gömülü terminal (xterm.js + pty) ile
   OpenCode'un kendi arayüzü. Kullanıcı yine tek bir program görür.
5. **Sürüm dosya adları** (Windows/Linux/macOS, x64/ARM64): `anomalyco/opencode` sürüm
   sayfasından alınıp `targets.json` desenlerine eklenecek.
6. **Küçük yerel modellerle kalite:** ajan iş akışı 7–9B modellerle sınırlı kalabilir; öneri
   listesinde kodlama/araç kullanımına uygun modeller öne çıkarılır.

### 11.7 Stowaway programı (USB'den çalışan tak-çalıştır uygulama)

Agent mode terminal değil, **pencereli bir program**dır. Prototip: `ui/app.html`.

**Dosyalar (USB kökünde, çift tıklanır):**

| Hedef | Dosya | Not |
|---|---|---|
| Windows | `Stowaway.exe` | Tauri, taşınabilir tek exe; WebView2 Windows 10/11'de hazır |
| macOS | `Stowaway.app` | imzasız → ilk açılışta sağ tık > Open; karantina notu KULLANIM'da |
| Linux | `Stowaway.AppImage` | exFAT'ta FUSE/izin sorunu olursa `start-linux.sh` → `--appimage-extract-and-run` |

`start-windows.bat` / `start-linux.sh` / `start-macos.command` yedek olarak kalır ve aynı programı açar.
Önceki tasarımdaki ayrı `stowaway-launcher` artık bu programın içindedir (model başlatma, port,
donanım kontrolü, süreçleri kapatma).

**Pencere düzeni:**
- Üstte sekmeler: **Agent** · **Browser** (Chat mode'da: **Chat** · **Browser**).
- Sol kenar çubuğu: çalışma klasörü, oturumlar, değişen dosyalar, dosya ağacı.
- Agent sekmesi: konuşma; araç adımları kart olarak (*Read*, *Edit* + diff, *Run* + çıktı);
  izin kartı: **Allow once · Always allow in this folder · Don't allow**; görev kutusu,
  `@ Add file`.
- Alt durum çubuğu: model ve arka uç, ajan durumu, internet durumu, kayıt yeri, **Stop and exit**.

**Ajan bağlantısı:** program OpenCode'u arka plan sunucusu olarak başlatır
(`opencode serve --hostname 127.0.0.1 --port <boş port>`, oturum başına rastgele `OPENCODE_PASSWORD`, HTTP Basic kullanıcı adı `opencode`) ve HTTP API ile konuşur — §12'de gerçek USB üzerinde test edildi:
oturum aç (`POST /api/session`), görev gönder (`POST /api/session/{id}/prompt`), olayları izle
(oturum günlüğü, `follow=true`), izin isteklerine yanıt ver. API deneysel olduğu için OpenCode
sürümü USB'de **sabitlenir**; hazırlayıcı yalnız test edilmiş sürümü koyar.

**Yerleşik web tarayıcısı (internet erişimli):**
- Browser sekmesi: geri/ileri/yenile, adres çubuğu, tam internet erişimi.
- **Güvenlik ayrımı:** sayfalar ayrı bir webview'da açılır; bu webview'a Tauri IPC/komut yetkisi
  verilmez (yabancı bir sayfa programın dosya/komut işlevlerine ulaşamaz).
- **Profil:** çerezler ve geçmiş `Session logs` ayarına uyar: `Save on USB` → `data/browser/`
  (WebView2 user data folder USB'de), `Temporary session` → kapanışta silinen geçici klasör.
- **Send page to agent:** açık sayfanın metni (başlık + ana içerik) ajana bağlam olarak eklenir.
- **Ajanın web erişimi** ayrı bir izindir (`Web access`: Ask first / Allow / Don't allow) ve
  OpenCode'un web okuma aracının izin kuralına çevrilir. Tarayıcıyı kullanıcı her zaman kullanabilir.
- İnternet yoksa tarayıcıda uyarı çıkar: *No internet connection. The model and agent keep
  working offline.* Model ve ajan internetsiz çalışmaya devam eder.

**Chat mode'da** aynı program açılır; Chat sekmesi llama-server'ın yerleşik sohbet arayüzünü
program içindeki webview'da gösterir, sohbet geçmişi profil klasöründe (USB ya da geçici) kalır.

### 11.8 Program, simge ve sürücü görünümü

Stowaway, USB'nin içinde **simgesi olan standart bir programdır**; kullanıcı USB'yi açıp simgeye
çift tıklar. Terminal ya da betik görmez.

```text
STOWAWAY (E:)
├── Stowaway.exe            ← Windows: simgeli program (çift tıkla)
├── Stowaway.app            ← macOS
├── Stowaway.AppImage       ← Linux
├── autorun.inf           ← yalnız sürücü simgesi ve etiketi (gizli)
└── Stowaway/               ← model, runtime, ajan, veri (gizli değil ama "dokunma" klasörü)
```

- **Simge:** `assets/icon.svg` (yeşil zemin, beyaz USB bellek, sarı yapay zekâ ışıltısı).
  Tauri'nin `tauri icon` komutu bundan `.ico` (Windows), `.icns` (macOS) ve PNG boyutlarını üretir.
  Aynı simge hazırlayıcı programda (Stowaway Builder) da kullanılır.
- **Sürücü simgesi:** `autorun.inf` içinde `icon=` ve `label=STOWAWAY` → Explorer'da USB, Stowaway
  simgesiyle görünür (Windows'un desteklediği durumlarda). macOS için isteğe bağlı `.VolumeIcon.icns`.
- **Takınca otomatik açılma yok:** Windows güvenlik nedeniyle USB'den otomatik program
  başlatmayı engeller. Bu yüzden akış: tak → USB'yi aç → **Stowaway** simgesine çift tıkla.
  Hazırlayıcının son ekranı bunu bir resimle gösterir.
- **Windows SmartScreen:** imzasız exe ilk açılışta uyarı verir; v1.0'da kod imzalama.
- **Betikler** (`start-*.bat/.sh/.command`) `Stowaway/` içinde yedek olarak kalır.

### 11.9 Aydınlık ve karanlık tema

Her iki program (hazırlayıcı ve USB'deki Stowaway) **aydınlık ve karanlık** temayla gelir.
- Başlık çubuğundaki düğme: **System → Light → Dark** (varsayılan: System, işletim sisteminin
  temasını izler). Seçim saklanır (hazırlayıcıda bilgisayarda, Stowaway'de USB'deki ayar dosyasında).
- Renkler tek bir ortak dosyada: `ui/theme.css` (CSS değişkenleri). İki program aynı paleti
  kullanır; yeni bir bileşen sabit renk yazmaz, değişken kullanır.
- Yerleşik tarayıcıdaki web sayfaları kendi renklerini kullanır; tema yalnız programın kendi
  arayüzüne uygulanır (sayfa `prefers-color-scheme` destekliyorsa ona da iletilir).

## 12. Uygulanabilirlik testi (2026-12-08, gerçek USB)

Amaç: Agent mode'un USB'den, internetsiz ve kurulumsuz çalışıp çalışmadığını görmek.

**Ortam:** Windows 11, AMD Ryzen 5 7430U, 15.4 GB RAM (testte yalnız ~1.5 GB boştu), GPU yok (CPU).
USB: Intenso Speed Line 29.3 GB. Model: Qwen3.5 4B Q4_K_M (2.47 GB). llama.cpp `b13071` (win-cpu-x64),
OpenCode `v2.4.6` (windows-x64). İki indirme de GitHub SHA-256 özetiyle doğrulandı.

### 12.1 Sonuçlar

| Adım | Sonuç |
|---|---|
| exFAT biçimlendirme (UAC ile yetkili yardımcı, disk adı/boyutu yeniden doğrulandı) | ✅ `Format-Volume … -AllocationUnitSize 1MB` |
| Modeli USB'ye yazma | ✅ 2.47 GB, **114 s, 22 MB/s**, SHA-256 aynı |
| llama-server'ı USB'den başlatma | ✅ `/health` hazır: **115 s** (yavaş USB + az boş RAM) |
| Araç çağrısı (`--jinja`) | ✅ `read_file({"path":"README.md"})` doğru döndü |
| Hız (CPU) | istem okuma **~40 token/s**, üretim **~4 token/s** |
| OpenCode verisini USB'de tutma | ✅ `HOME`/`USERPROFILE`/`XDG_*` → USB; `TEMP`/`TMP` de yönlendirilmeli. Kullanıcı profiline hiçbir şey yazılmadı |
| OpenCode'un internetsiz açılması | ✅ sunucu **1 s**'de açıldı, dış bağlantı yok (sahte proxy ile internet kapalıydı) |
| Yerel sağlayıcı (`@opencode/ai/providers/openai-compatible`) | ✅ **OpenCode'un içinde geliyor**, indirme gerekmedi; V2 yapılandırması (§11.4) doğru |
| Türkçe karakterli ve boşluklu yol (`…\Proje Çalışması\invoice-tool`) | ✅ okuma/yazma/komut sorunsuz |
| Gerçek görev: "test başarısız, nedenini bul, düzelt" | ✅ ajan dosyaları okudu, `src/dates.js`'i doğru düzeltti; her komut ve dosya değişikliğinde izin istedi |
| İzin akışı API ile | ✅ `permission` listesi + `reply {decision: "once"}` |

Görev süresi: **~15 dk**; ilk yanıt **~4 dk** (OpenCode'un sistem istemi ~10 000 token, CPU'da 40 token/s).
Küçük modelin kusurları: var olan test dosyasını "yok" sanıp yeniden yazdı, `npm test` hatasını yanlışlıkla
Türkçe karakterlere bağladı (asıl neden testin kendi `package.json` betiğiydi). Düzeltme yine de doğruydu.

### 12.2 Tasarıma etkileri (uygulanacak)

1. **llama.cpp sürümü:** `/releases/latest` değil, en yeni `bNNNNN` ön sürümü (§7). macOS/Linux `.tar.gz`.
2. **llama-server güvenliği:** varsayılan CORS *tüm kökenlere açık*. Yerleşik tarayıcıdaki bir site yerel modele
   istek atabilir → her oturumda rastgele **`--api-key`**; aynı anahtar OpenCode yapılandırmasına yazılır.
3. **OpenCode'u özel sunucu olarak çalıştır:** `opencode serve --hostname 127.0.0.1 --port <boş>`.
   Ortak arka plan servisi (port 28894) bilgisayarda kurulu OpenCode Desktop ile **çakıştı** — USB kopyası
   asla ortak servisi kullanmamalı.
4. **API kimlik doğrulaması:** sunucu şifresiz istekleri reddeder (401). `OPENCODE_PASSWORD` (oturum başına
   rastgele) + HTTP Basic, kullanıcı adı `opencode`. API tanımı: `GET /openapi.json` (168 yol).
5. **Gerçek API uçları** (deneysel değil, `session.*`): `POST /api/session` (`location.directory`),
   `POST /api/session/{id}/prompt` (`text`), `GET /api/event`, `GET /api/session/{id}/permission`,
   `POST /api/session/{id}/permission/{requestID}/reply` → `decision: once | always | reject`
   (= arayüzdeki *Allow once · Always allow in this folder · Don't allow*).
6. **Yalnız USB modeli:** OpenCode kendiliğinden çevrimiçi ücretsiz modelleri ve **bilgisayardaki Ollama'yı**
   (127.0.0.1:11434) ekliyor ve bağlanıyor. Advanced settings → *Use only the model on this USB* (varsayılan açık):
   diğer sağlayıcılar yapılandırmada kapatılır.
7. **OpenCode'un kendi web arayüzü:** `opencode serve` bir web arayüzü de sunuyor (çevrimdışı çalışıyor). Kendi
   arayüzümüz için yedek yol olarak gömülebilir (§11.6).
8. **Performans:** CPU'da ajan yavaş. Öneriler: GPU arka uçlarını (Vulkan) v0.2'den öne almak; Agent mode için
   en az 16 GB RAM ve 7–8B araç destekli model önermek; ilk yanıtın uzun sürebileceğini arayüzde söylemek
   (*"The first answer can take a few minutes on this computer"*); llama-server istem önbelleği sayesinde sonraki
   adımlar daha hızlı.
9. **Kapasite uyarıları** (arayüze eklendi): yazılacak dosyaların tek tek boyutu, toplam, USB'de kalacak boş alan,
   FAT32'de 4 GB üstü dosya engeli, az boş alan uyarısı, hedef bilgisayarda gereken bellek, tahmini yazma süresi
   (ölçülen ~22 MB/s'ye göre 25 MB/s varsayımı) ve yazmadan önce özet onay penceresi.

## 13. Açık kararlar

1. ~~Kesin proje adı~~ → **STOWAWAY** (Stowaway Builder + Stowaway).
2. Biçimlendirme açıkken dosyalar kökte mi, yine `Stowaway/` altında mı? (Öneri: her durumda `Stowaway/` — tutarlı.)
3. Windows ARM64 hedefi için hazırlayıcının kendisinin de ARM64 sürümü olsun mu? (Öneri: v1.0.)
