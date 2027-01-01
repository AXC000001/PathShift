**Versión de prueba, sin terminar.** Úsala solo con las carpetas de prueba de esta página, nunca con las tuyas.
*Unfinished test build: use it only with test folders.*

Sirve desde una USB de Linux en modo live, sin instalar nada: todo queda en la memoria y desaparece al apagar.

## 1. Descargar y abrir

En una terminal, con internet:

```
cd ~ && curl -fLO https://github.com/AXC000001/PathShift/releases/download/prueba-linux/pathshift-linux.tar.gz && tar -xzf pathshift-linux.tar.gz && ./pathshift
```

## 2. Preparar las carpetas de prueba

En otra terminal, una línea cada vez. Las carpetas:

```
mkdir -p ~/Prueba/Juego/partidas ~/Prueba/Fotos && echo hola > ~/Prueba/Juego/partidas/uno.txt && echo hola > ~/Prueba/Fotos/a.txt && head -c 200M /dev/urandom > ~/Prueba/Juego/grande.bin
```

Un disco de mentira, que es un archivo en la memoria. No toca ninguno de los discos de la PC:

```
truncate -s 1G ~/disco.img && mkfs.ext4 -q ~/disco.img && sudo mkdir -p /mnt/prueba && sudo mount ~/disco.img /mnt/prueba && sudo chown $USER /mnt/prueba
```

## 3. Qué probar

**La ventana**
- Abre, y se ve bien: letra, iconos, colores y animaciones.
- Se mueve desde la barra de arriba, se estira por los bordes, y se puede minimizar, maximizar y cerrar.
- En la tarjeta de discos salen «Sistema» y «prueba».

**Mover y deshacer**
- Mover `Prueba/Juego` a `/mnt/prueba`. Después, `Prueba/Juego` tiene que enseñar los mismos archivos.
- Deshacerlo en «Mis enlaces». La carpeta vuelve a su sitio, con todo.
- Copiar `Prueba/Fotos` en el gestor de archivos con Ctrl + C y pegarla en PathShift con Ctrl + V.

**Menú y «Ver»**
- «Ver», en «Mis enlaces», abre el gestor de archivos con el enlace seleccionado.
- Configuración, General, «PathShift en el menú de aplicaciones»: encenderlo, cerrar PathShift y abrirlo desde el menú. Su icono tiene que salir en la barra de tareas. Al apagarlo, desaparece del menú.

**Otra vez abierto**
- Abrir PathShift con uno ya abierto no saca una segunda ventana. Puede que la primera no se ponga delante.

## Si algo falla

- Si no abre, lo que diga la terminal ayuda a saber por qué.
- Si falla la barra de arriba, prueba con la del escritorio:

```
PATHSHIFT_SYSTEM_BAR=1 ~/pathshift
```
