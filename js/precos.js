
const API = "http://127.0.0.1:3000";

const token = sessionStorage.getItem(
    "curriculoflow_token"
);

const btnFree =
    document.getElementById("btnFree");

const btnPro =
    document.getElementById("btnPro");

const linkConta =
    document.getElementById("linkConta");

const statusPlano =
    document.getElementById("statusPlano");

let autenticado = false;

let planoAtual = null;

let assinaturaAtual = null;

// AUTENTICAÇÃO

function voltarLogin() {

    sessionStorage.removeItem(
        "curriculoflow_token"
    );

    window.location.href = "login.html";

}

// REQUISIÇÕES

async function requisicao(
    rota,
    metodo = "GET"
) {

    const resposta = await fetch(
        `${API}${rota}`,
        {
            method: metodo,

            headers: {
                "Authorization": `Bearer ${token}`
            }
        }
    );

    if (resposta.status === 401) {

        voltarLogin();

        throw new Error("Sessão expirada.");

    }

    if (!resposta.ok) {

        throw new Error(
            await resposta.text()
            || "Erro no servidor."
        );

    }

    return resposta.json();

}

// VALIDAR CHECKOUT

function checkoutValido(endereco) {

    try {

        const url = new URL(endereco);

        const dominios = [
            "www.mercadopago.com.br",
            "mercadopago.com.br",
            "www.mercadopago.com",
            "mercadopago.com"
        ];

        return url.protocol === "https:"
            && !url.username
            && !url.password
            && dominios.includes(url.hostname);

    } catch {

        return false;

    }

}

// ATUALIZAR BOTÕES

function atualizarBotoes() {

    btnFree.disabled = false;
    btnPro.disabled = false;

    if (!autenticado) {

        btnFree.textContent = "Começar grátis";

        btnPro.textContent = "Assinar Pro";

        return;

    }

    if (planoAtual === "pro") {

        btnFree.textContent = "Plano gratuito";

        btnPro.textContent = "Seu plano atual";

        btnFree.disabled = true;
        btnPro.disabled = true;

        return;

    }

    btnFree.textContent = "Seu plano atual";

    btnPro.textContent = "Assinar Pro";

    if (assinaturaAtual?.status === "pending") {

        if (
            checkoutValido(
                assinaturaAtual.checkout_url
            )
        ) {

            btnPro.textContent =
                "Continuar pagamento";

        } else {

            btnPro.textContent =
                "Assinatura em processamento";

            btnPro.disabled = true;

        }

    }

    if (
        assinaturaAtual?.status === "authorized"
        || assinaturaAtual?.status === "paused"
    ) {

        btnPro.textContent =
            "Assinatura existente";

        btnPro.disabled = true;

    }

}

// CONSULTAR ASSINATURA

async function verificarPlano() {

    if (!token) {

        atualizarBotoes();

        return;

    }

    btnFree.disabled = true;
    btnPro.disabled = true;

    try {

        const dados = await requisicao(
            "/api/assinatura"
        );

        autenticado = true;

        planoAtual = dados.plano;

        assinaturaAtual = dados.assinatura;

        linkConta.textContent = "Meu painel";

        linkConta.href = "dashboard.html";

        atualizarBotoes();

    } catch (erro) {

        console.error(erro);

        statusPlano.textContent =
            "Não foi possível consultar sua assinatura. Recarregue a página.";

        btnPro.disabled = true;
        btnFree.disabled = true;

    }

}

// PLANO GRATUITO

btnFree.addEventListener("click", () => {

    window.location.href = autenticado
        ? "dashboard.html"
        : "cadastro.html";

});

// CRIAR ASSINATURA PRO

async function assinarPro() {

    if (!autenticado) {

        window.location.href = "login.html";

        return;

    }

    if (planoAtual === "pro") {
        return;
    }

    btnPro.disabled = true;

    btnPro.textContent =
        "Preparando pagamento...";

    statusPlano.textContent =
        "Conectando ao Mercado Pago.";

    let redirecionando = false;

    try {

        const dados = await requisicao(
            "/api/assinatura",
            "POST"
        );

        assinaturaAtual = dados;

        if (!checkoutValido(dados.checkout_url)) {

            throw new Error(
                "Endereço de pagamento inválido."
            );

        }

        statusPlano.textContent =
            "Redirecionando para o Mercado Pago...";

        redirecionando = true;

        window.location.assign(
            dados.checkout_url
        );

    } catch (erro) {

        console.error(erro);

        statusPlano.textContent = erro.message;

        // Consultar o servidor novamente
        // antes de permitir outra tentativa.

        await verificarPlano();

    } finally {

        if (!redirecionando && autenticado) {

            // verificarPlano já atualiza os botões.
            // Se a consulta falhar, permanecem bloqueados.

        }

    }

}

btnPro.addEventListener(
    "click",
    assinarPro
);

// INICIALIZAÇÃO

verificarPlano();