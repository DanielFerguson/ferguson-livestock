export function base64UrlToBuffer(value: string): ArrayBuffer {
    const base64 = (value + '='.repeat((4 - (value.length % 4)) % 4)).replace(/-/g, '+').replace(/_/g, '/');
    const binary = atob(base64);
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i++) {
        bytes[i] = binary.charCodeAt(i);
    }
    return bytes.buffer;
}

export function bufferToBase64Url(buffer: ArrayBuffer | null | undefined): string | null {
    if (!buffer) {
        return null;
    }
    const bytes = new Uint8Array(buffer);
    let binary = '';
    for (const byte of bytes) {
        binary += String.fromCharCode(byte);
    }
    return btoa(binary).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

interface RawDescriptor {
    id: string;
    type: PublicKeyCredentialType;
    transports?: AuthenticatorTransport[];
}

interface RawRequestOptions {
    publicKey: {
        challenge: string;
        timeout?: number;
        rpId?: string;
        allowCredentials?: RawDescriptor[];
        userVerification?: UserVerificationRequirement;
    };
}

interface RawCreationOptions {
    publicKey: {
        challenge: string;
        rp: PublicKeyCredentialRpEntity;
        user: {
            id: string;
            name: string;
            displayName: string;
        };
        pubKeyCredParams: PublicKeyCredentialParameters[];
        timeout?: number;
        excludeCredentials?: RawDescriptor[];
        authenticatorSelection?: AuthenticatorSelectionCriteria;
        attestation?: AttestationConveyancePreference;
    };
}

export function decodeRequestOptions(raw: RawRequestOptions): CredentialRequestOptions {
    const pk = raw.publicKey;
    return {
        publicKey: {
            challenge: base64UrlToBuffer(pk.challenge),
            timeout: pk.timeout,
            rpId: pk.rpId,
            userVerification: pk.userVerification,
            allowCredentials: pk.allowCredentials?.map((item) => ({
                id: base64UrlToBuffer(item.id),
                type: item.type,
                transports: item.transports,
            })),
        },
    };
}

export function encodeAssertionCredential(credential: PublicKeyCredential) {
    const response = credential.response as AuthenticatorAssertionResponse;
    return {
        id: credential.id,
        rawId: bufferToBase64Url(credential.rawId),
        type: credential.type,
        authenticatorAttachment: credential.authenticatorAttachment,
        clientExtensionResults: credential.getClientExtensionResults(),
        response: {
            clientDataJSON: bufferToBase64Url(response.clientDataJSON),
            authenticatorData: bufferToBase64Url(response.authenticatorData),
            signature: bufferToBase64Url(response.signature),
            userHandle: bufferToBase64Url(response.userHandle),
        },
    };
}

export function decodeCreationOptions(raw: RawCreationOptions): CredentialCreationOptions {
    const pk = raw.publicKey;
    return {
        publicKey: {
            challenge: base64UrlToBuffer(pk.challenge),
            rp: pk.rp,
            user: {
                id: base64UrlToBuffer(pk.user.id),
                name: pk.user.name,
                displayName: pk.user.displayName,
            },
            pubKeyCredParams: pk.pubKeyCredParams,
            timeout: pk.timeout,
            authenticatorSelection: pk.authenticatorSelection,
            attestation: pk.attestation,
            excludeCredentials: pk.excludeCredentials?.map((item) => ({
                id: base64UrlToBuffer(item.id),
                type: item.type,
                transports: item.transports,
            })),
        },
    };
}

export function encodeRegistrationCredential(credential: PublicKeyCredential) {
    const response = credential.response as AuthenticatorAttestationResponse & {
        getTransports?: () => string[];
    };
    return {
        id: credential.id,
        rawId: bufferToBase64Url(credential.rawId),
        type: credential.type,
        authenticatorAttachment: credential.authenticatorAttachment,
        clientExtensionResults: credential.getClientExtensionResults(),
        response: {
            clientDataJSON: bufferToBase64Url(response.clientDataJSON),
            attestationObject: bufferToBase64Url(response.attestationObject),
            transports: typeof response.getTransports === 'function' ? response.getTransports() : undefined,
        },
    };
}
