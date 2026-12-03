const elementos = document.querySelectorAll(
    '.card, .secao > h2, .secao > .tag'
);

if ('IntersectionObserver' in window) {

    const observador = new IntersectionObserver(
        (entradas) => {

            entradas.forEach(entrada => {

                if (entrada.isIntersecting) {

                    entrada.target.classList.add('visivel');

                    observador.unobserve(entrada.target);

                }

            });

        },
        {
            threshold: 0.1
        }
    );

    elementos.forEach(elemento => {

        elemento.classList.add('revelar');

        observador.observe(elemento);

    });

}