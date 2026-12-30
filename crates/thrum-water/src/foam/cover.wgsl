    return vec4(air, max(mix(lace, wake, wet), front), fresh_share(sample.stocks), stocks.w);
}
