"""Gera o ícone de documento dos projetos .mzk (página com canto dobrado + mosaico).

Uso: python scripts/make_doc_icon.py  (a partir de app/). Saída: src-tauri/icons/mzk.ico e mzk.png.
Desenhado em 1024 px e reduzido; nos tamanhos pequenos o mosaico fica 3x3 para não virar borrão.
"""
from pathlib import Path

from PIL import Image, ImageDraw

AQUI = Path(__file__).resolve().parent.parent / "src-tauri" / "icons"
CORES = [
    "#255a1d", "#5eaa3d", "#a0d65c", "#eec44a",
    "#358a78", "#255a1d", "#5eaa3d", "#a0d65c",
    "#79c9a8", "#358a78", "#255a1d", "#5eaa3d",
    "#eec44a", "#79c9a8", "#358a78", "#255a1d",
]
CORES_3 = ["#255a1d", "#5eaa3d", "#eec44a", "#358a78", "#a0d65c", "#255a1d", "#eec44a", "#79c9a8", "#5eaa3d"]


def desenhar(n: int) -> Image.Image:
    S = 1024
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    # página: 76% da largura, centralizada; canto superior direito dobrado
    x0, x1 = int(S * 0.14), int(S * 0.86)
    y0, y1 = int(S * 0.04), int(S * 0.96)
    dobra = int(S * 0.22)
    r = int(S * 0.05)
    contorno = "#1a221c"
    pagina = [(x0, y0 + r), (x0 + r, y0), (x1 - dobra, y0), (x1, y0 + dobra), (x1, y1 - r), (x1 - r, y1), (x0 + r, y1), (x0, y1 - r)]
    d.polygon(pagina, fill="#f4f7f2", outline=contorno, width=int(S * 0.025))
    # orelha da dobra
    d.polygon([(x1 - dobra, y0), (x1 - dobra, y0 + dobra), (x1, y0 + dobra)], fill="#cfd8cc", outline=contorno, width=int(S * 0.025))
    # mosaico na parte de baixo da página, sobre um quadro escuro como o ícone do app
    lado = int(S * 0.56)
    mx0 = (S - lado) // 2
    my0 = int(S * 0.34)
    d.rounded_rectangle([mx0, my0, mx0 + lado, my0 + lado], radius=int(lado * 0.16), fill="#161d1a")
    pad = lado * 0.10
    gap = lado * (0.035 if n == 4 else 0.05)
    cel = (lado - 2 * pad - (n - 1) * gap) / n
    cores = CORES if n == 4 else CORES_3
    for i in range(n):
        for j in range(n):
            cx = mx0 + pad + j * (cel + gap)
            cy = my0 + pad + i * (cel + gap)
            d.rounded_rectangle([cx, cy, cx + cel, cy + cel], radius=cel * 0.2, fill=cores[i * n + j])
    return img


def main() -> None:
    grande = desenhar(4)
    pequeno = desenhar(3)
    tamanhos = [16, 20, 24, 32, 40, 48, 64, 128, 256]
    imgs = [(pequeno if t <= 32 else grande).resize((t, t), Image.LANCZOS) for t in tamanhos]
    imgs[-1].save(AQUI / "mzk.ico", format="ICO", sizes=[(t, t) for t in tamanhos], append_images=imgs[:-1])
    grande.resize((256, 256), Image.LANCZOS).save(AQUI / "mzk.png")
    print("ok:", AQUI / "mzk.ico")


if __name__ == "__main__":
    main()
