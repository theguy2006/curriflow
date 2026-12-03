
const API = "http://127.0.0.1:3000";

const token = sessionStorage.getItem(
    "curriculoflow_token"
);


// ELEMENTOS DO DASHBOARD

const painel =
    document.getElementById("painel");

const statusPainel =
    document.getElementById("statusPainel");

const btnSair =
    document.getElementById("btnSair");

const lista =
    document.getElementById("listaCurriculos");

const estadoVazio =
    document.getElementById("estadoVazio");

const statusCurriculos =
    document.getElementById("statusCurriculos");


// ELEMENTOS DO PLANO

const planoAtual =
    document.getElementById("planoAtual");

const consumoIA =
    document.getElementById("consumoIA");

const limiteCurriculos =
    document.getElementById("limiteCurriculos");

const progressoIA =
    document.getElementById("progressoIA");


// AUTENTICAÇÃO

function redirecionarLogin() {

    sessionStorage.removeItem(
        "curriculoflow_token"
    );

    window.location.replace("login.html");

}

async function requisicao(rota, metodo = "GET") {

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

        redirecionarLogin();

        throw new Error("Sessão expirada.");

    }

    if (!resposta.ok) {

        throw new Error(
            await resposta.text()
            || "Erro no servidor."
        );

    }

    return resposta;

}


// CARREGAR DASHBOARD

async function carregarDashboard() {

    if (!token) {

        redirecionarLogin();

        return;

    }

    try {

        const resposta =
            await requisicao("/api/me");

        const usuario = await resposta.json();

        const primeiroNome = usuario.nome
            .trim()
            .split(/\s+/)[0];

        document.getElementById(
            "saudacao"
        ).textContent = `Olá, ${primeiroNome}! 👋`;

        document.getElementById(
            "nomePerfil"
        ).textContent = usuario.nome;

        document.getElementById(
            "avatar"
        ).textContent =
            primeiroNome.charAt(0).toUpperCase();

        painel.hidden = false;

        statusPainel.hidden = true;

        await Promise.all([
            carregarCurriculos(),
            carregarPlano()
        ]);

    } catch (erro) {

        statusPainel.hidden = false;

        statusPainel.textContent =
            "Não foi possível carregar o painel.";

        console.error(erro);

    }

}


// CARREGAR PLANO E LIMITES

async function carregarPlano() {

    try {

        const resposta =
            await requisicao("/api/plano");

        const dados = await resposta.json();

        const pro = dados.plano === "pro";

        planoAtual.textContent =
            pro ? "Pro" : "Free";

        planoAtual.style.color =
            pro ? "#a78bfa" : "";

        consumoIA.textContent =
            `${dados.ia_utilizada}/${dados.ia_limite}`;

        limiteCurriculos.textContent =
            dados.curriculos_limite === null
                ? "Currículos ilimitados"
                : `${dados.curriculos_utilizados}/${dados.curriculos_limite} currículos`;

        const porcentagem = dados.ia_limite > 0
            ? Math.min(
                100,
                Math.max(
                    0,
                    dados.ia_utilizada / dados.ia_limite * 100
                )
            )
            : 0;

        progressoIA.style.width =
            `${porcentagem}%`;

        // COR DA BARRA DE CONSUMO

        if (porcentagem >= 100) {

            progressoIA.style.background =
                "#ef4444";

        } else if (porcentagem >= 80) {

            progressoIA.style.background =
                "#f59e0b";

        } else {

            progressoIA.style.background =
                "#8b5cf6";

        }

        // INFORMAÇÕES SOBRE O LIMITE

        const restantes = Math.max(
            0,
            dados.ia_limite - dados.ia_utilizada
        );

        consumoIA.title =
            `${restantes} gerações disponíveis hoje`;

        if (dados.curriculos_limite !== null) {

            const vagas = Math.max(
                0,
                dados.curriculos_limite
                - dados.curriculos_utilizados
            );

            limiteCurriculos.title =
                `${vagas} vagas disponíveis`;

        } else {

            limiteCurriculos.title =
                "Sem limite de currículos";

        }

    } catch (erro) {

        console.error(erro);

        if (planoAtual) {
            planoAtual.textContent = "Indisponível";
        }

        if (consumoIA) {
            consumoIA.textContent = "—";
        }

        if (limiteCurriculos) {
            limiteCurriculos.textContent =
                "Erro ao consultar limites";
        }

        if (progressoIA) {
            progressoIA.style.width = "0%";
        }

    }

}


// LISTAR CURRÍCULOS

async function carregarCurriculos() {

    statusCurriculos.textContent =
        "Carregando currículos...";

    estadoVazio.hidden = true;

    try {

        const resposta =
            await requisicao("/api/curriculos");

        const curriculos = await resposta.json();

        lista.replaceChildren();

        document.getElementById(
            "totalCurriculos"
        ).textContent = curriculos.length;

        estadoVazio.hidden =
            curriculos.length !== 0;

        curriculos.forEach(curriculo => {

            criarCard(curriculo);

        });

        statusCurriculos.textContent = "";

    } catch (erro) {

        statusCurriculos.textContent =
            erro.message;

        console.error(erro);

    }

}


// CRIAR CARD DO CURRÍCULO

function criarCard(curriculo) {

    const card =
        document.createElement("article");

    card.className = "curriculo-card";


    const icone =
        document.createElement("div");

    icone.className = "curriculo-icone";

    icone.textContent = "📄";


    const titulo =
        document.createElement("h3");

    titulo.textContent = curriculo.titulo;


    const descricao =
        document.createElement("p");

    descricao.textContent =
        curriculo.dados?.cargo
        || "Currículo profissional";


    const acoes =
        document.createElement("div");

    acoes.className = "curriculo-acoes";


    const editar =
        document.createElement("a");

    editar.className = "btn-editar";

    editar.textContent = "Editar";

    editar.href =
        `editor.html?id=${encodeURIComponent(curriculo.id)}`;


    const excluir =
        document.createElement("button");

    excluir.className = "btn-excluir";

    excluir.type = "button";

    excluir.textContent = "Excluir";

    excluir.addEventListener("click", () => {

        excluirCurriculo(
            curriculo.id,
            curriculo.titulo,
            excluir
        );

    });


    acoes.append(editar, excluir);

    card.append(
        icone,
        titulo,
        descricao,
        acoes
    );

    lista.appendChild(card);

}


// EXCLUIR CURRÍCULO

async function excluirCurriculo(
    id,
    titulo,
    botao
) {

    const confirmar = window.confirm(
        `Deseja excluir "${titulo}"?\n\nEssa ação não poderá ser desfeita.`
    );

    if (!confirmar) {
        return;
    }

    botao.disabled = true;

    botao.textContent = "Excluindo...";

    try {

        await requisicao(
            `/api/curriculos/${id}`,
            "DELETE"
        );

        // ATUALIZAR LISTA E LIMITES

        await Promise.all([
            carregarCurriculos(),
            carregarPlano()
        ]);

    } catch (erro) {

        alert(erro.message);

        console.error(erro);

    } finally {

        botao.disabled = false;

        botao.textContent = "Excluir";

    }

}


// LOGOUT

async function sairDaConta() {

    btnSair.disabled = true;

    btnSair.textContent = "Saindo...";

    try {

        const resposta = await fetch(
            `${API}/api/logout`,
            {
                method: "POST",

                headers: {
                    "Authorization": `Bearer ${token}`
                }
            }
        );

        if (!resposta.ok && resposta.status !== 401) {

            throw new Error(
                "Erro ao encerrar sessão."
            );

        }

        redirecionarLogin();

    } catch (erro) {

        alert(
            "Não foi possível encerrar a sessão."
        );

        console.error(erro);

        btnSair.disabled = false;

        btnSair.textContent = "Sair da conta";

    }

}


// EVENTOS

btnSair.addEventListener(
    "click",
    sairDaConta
);


// ATUALIZAR AO RETORNAR PELO NAVEGADOR

window.addEventListener("pageshow", evento => {

    if (evento.persisted) {

        carregarDashboard();

    }

});


// INICIALIZAÇÃO

carregarDashboard();



async function carregarGerenciamentoAssinatura() {

    const tokenAssinatura = sessionStorage.getItem(
        "curriculoflow_token"
    );

    if (!tokenAssinatura) return;

    const nome = document.getElementById(
        "assinaturaNome"
    );

    const status = document.getElementById(
        "assinaturaStatus"
    );

    const valor = document.getElementById(
        "assinaturaValor"
    );

    const validade = document.getElementById(
        "assinaturaValidade"
    );

    const upgrade = document.getElementById(
        "assinaturaUpgrade"
    );

    const cancelar = document.getElementById(
        "cancelarAssinatura"
    );

    const mensagem = document.getElementById(
        "assinaturaMensagem"
    );

    try {

        const resposta = await fetch(
            "http://127.0.0.1:3000/api/assinatura/gerenciar",
            {
                headers: {
                    Authorization: `Bearer ${tokenAssinatura}`
                }
            }
        );

        if (resposta.status === 401) {

            sessionStorage.removeItem(
                "curriculoflow_token"
            );

            window.location.href = "login.html";

            return;
        }

        if (!resposta.ok) {

            throw new Error(
                "Erro ao consultar assinatura"
            );

        }

        const dados = await resposta.json();


        // NOME DO PLANO

        nome.textContent = dados.plano === "pro"
            ? "CurrículoFlow Pro"
            : "CurrículoFlow Free";


        // STATUS

        const statusTraduzidos = {

            authorized: "Autorizada",

            pending: "Pendente",

            paused: "Pausada",

            cancelled: "Cancelada",

            failed: "Falhou",

            sem_assinatura: "Gratuito"

        };

        status.textContent =
            statusTraduzidos[dados.status]
            || dados.status;


        // PREÇO

        valor.textContent = Number(
            dados.valor
        ).toLocaleString("pt-BR", {

            style: "currency",

            currency: "BRL"

        });


        // VALIDADE

        if (dados.acesso_ate) {

            const data = new Date(
                dados.acesso_ate.replace(" ", "T")
            );

            validade.textContent =
                Number.isNaN(data.getTime())
                    ? dados.acesso_ate
                    : data.toLocaleDateString("pt-BR");

        } else {

            validade.textContent = "Sem validade ativa";

        }


        // BOTÕES

        upgrade.hidden = dados.plano === "pro";

        cancelar.hidden = !dados.pode_cancelar;

        cancelar.disabled = !dados.pode_cancelar;

        // MENSAGEM

        if (dados.status === "cancelled") {

    mensagem.textContent =
        "Renovação cancelada. O acesso pago permanece até o vencimento.";

} else {

    mensagem.textContent = "";

}

    } catch (erro) {

        console.error(erro);

        nome.textContent = "Assinatura indisponível";

        status.textContent = "Erro";

        mensagem.textContent =
            "Não foi possível carregar sua assinatura.";

    }

}

carregarGerenciamentoAssinatura();
